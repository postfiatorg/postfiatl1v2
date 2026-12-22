use super::*;
use postfiat_types::{
    SolanaProofOperation, SOLANA_ACTIVATION_HEIGHT, SOLANA_DEPOSIT_PROOF, SOLANA_HANDOFF_PROOF,
};

fn profile() -> VaultBridgeRouteProfileV1 {
    serde_json::from_str(include_str!("../../testdata/solana-bridge/profile.json")).unwrap()
}

fn initial(
    key: &postfiat_crypto_provider::MlDsa65KeyPair,
) -> (Genesis, GovernanceState, LedgerState) {
    let genesis = Genesis::new("postfiat-local");
    let mut governance = GovernanceState::new(1);
    governance.apply(amendment(
        GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
        1,
        0,
    ));
    let family =
        AssetDefinition::new(&genesis.chain_id, "solana-test-issuer", "pfUSDC", 1, 6).unwrap();
    assert_eq!(family.asset_id, profile().asset_id);
    let mut ledger = LedgerState::new(vec![
        Account::new(
            address_from_public_key(&key.public_key),
            10_000_000_000,
            Some(bytes_to_hex(&key.public_key)),
        ),
        Account::new(format!("pf{}", "33".repeat(20)), 10_000_000, None),
    ]);
    ledger.nav_assets.push(
        NavTrackedAsset::new(
            &family.asset_id,
            &family.issuer,
            &family.issuer,
            "fixture-profile",
            "USDC_ATOMS",
            &family.issuer,
        )
        .unwrap(),
    );
    ledger.asset_definitions.push(family);
    (genesis, governance, ledger)
}

fn signed_proof(
    genesis: &Genesis,
    ledger: &LedgerState,
    profile: &VaultBridgeRouteProfileV1,
    key: &postfiat_crypto_provider::MlDsa65KeyPair,
    kind: &str,
    seq: u64,
) -> SignedAssetTransaction {
    let fixture = match kind {
        SOLANA_HANDOFF_PROOF => "handoff",
        SOLANA_DEPOSIT_PROOF => "deposit",
        _ => unreachable!(),
    };
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/solana-bridge");
    let submitter = address_from_public_key(&key.public_key);
    let op = SolanaProofOperation {
        submitter: submitter.clone(),
        profile_hash: profile.profile_hash().unwrap(),
        proof_kind: kind.into(),
        proof: std::fs::read(dir.join(format!("{fixture}.groth16"))).unwrap(),
        public_values: std::fs::read(dir.join(format!("{fixture}.values"))).unwrap(),
    };
    let tx = signed_asset_transaction_for_test(
        genesis,
        ledger,
        &submitter,
        &bytes_to_hex(&key.public_key),
        &bytes_to_hex(&key.private_key),
        "solana_bridge_proof_v1",
        seq,
        AssetTransactionOperation::SolanaBridgeProof(op),
    );
    serde_json::from_slice(&serde_json::to_vec(&tx).unwrap()).unwrap()
}

#[test]
fn activation_is_disabled_by_default_and_refuses_early_execution() {
    let key = ml_dsa_65_keygen().unwrap();
    let (genesis, mut governance, mut ledger) = initial(&key);
    let profile = profile();
    let before = ledger.clone();
    assert!(!activate_route(&mut governance, &mut ledger, &profile).accepted);
    assert_eq!(ledger, before);
    let proof = signed_proof(&genesis, &ledger, &profile, &key, SOLANA_DEPOSIT_PROOF, 1);
    assert_eq!(
        execute_route_candidate(&genesis, &governance, &mut ledger, proof.clone(), 10).code,
        "solana_bridge_disabled"
    );
    assert_eq!(ledger, before);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 11, 0));
    assert!(!activate_route(&mut governance, &mut ledger, &profile).accepted);
    assert_eq!(ledger, before);
    assert_eq!(
        execute_route_candidate(&genesis, &governance, &mut ledger, proof, 10).code,
        "solana_bridge_disabled"
    );
    assert_eq!(ledger, before);
    assert!(serde_json::to_value(&ledger)
        .unwrap()
        .get("solana_route")
        .is_none());
}

#[test]
fn real_groth16_credit_replay_and_handoff_converge_on_six_replicas() {
    let key = ml_dsa_65_keygen().unwrap();
    let (genesis, governance, ledger) = initial(&key);
    let profile = profile();
    let mut replicas = Vec::new();
    for _ in 0..6 {
        let mut governance = governance.clone();
        let mut ledger = ledger.clone();
        governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
        let receipt = activate_route(&mut governance, &mut ledger, &profile);
        assert!(receipt.accepted, "{}", receipt.message);
        replicas.push((governance, ledger));
    }
    let mut ordered = Vec::new();
    for (kind, seq, height, expected) in [
        (SOLANA_DEPOSIT_PROOF, 1, 10, "accepted"),
        (SOLANA_DEPOSIT_PROOF, 2, 11, "duplicate_solana_deposit"),
        (SOLANA_HANDOFF_PROOF, 2, 12, "accepted"),
        (SOLANA_HANDOFF_PROOF, 3, 13, "invalid_solana_handoff"),
    ] {
        let tx = signed_proof(&genesis, &replicas[0].1, &profile, &key, kind, seq);
        ordered.push(postfiat_execution::asset_transaction_tx_id(&tx));
        let mut roots = Vec::new();
        for (governance, ledger) in &mut replicas {
            let before = ledger.clone();
            let receipt = execute_route_candidate(&genesis, governance, ledger, tx.clone(), height);
            assert_eq!(receipt.code, expected, "{}", receipt.message);
            if !receipt.accepted {
                assert_eq!(*ledger, before);
            }
            assert_eq!(ledger.trustlines.len(), 1);
            let bucket = &ledger.vault_bridge_bucket_states[0];
            assert_eq!(
                profile
                    .bucket_source_series_id(&genesis.chain_id, bucket)
                    .unwrap(),
                ledger.trustlines[0].asset_id
            );
            assert_eq!(
                ledger.trustlines[0].account,
                format!("pf{}", "33".repeat(20))
            );
            assert_eq!(ledger.trustlines[0].balance, 5_000_000);
            assert_eq!(
                ledger.asset_definitions[1].asset_family_id,
                profile.asset_id
            );
            assert_eq!(
                ledger.trustlines[0].asset_id,
                ledger.asset_definitions[1].asset_id
            );
            let client = &ledger.solana_route.as_ref().unwrap().client;
            if height >= 12 {
                assert_eq!((client.epoch, client.total_stake.as_str()), (1, "125"));
                assert_ne!(
                    client.validator_set_hash,
                    profile.solana.as_ref().unwrap().anchor.validator_set_hash
                );
            } else {
                assert_eq!(client, &profile.solana.as_ref().unwrap().anchor);
            }
            roots.push(
                replicated_state_root(
                    &genesis,
                    governance,
                    ledger,
                    &ordered,
                    &ShieldedState::empty(),
                    &BridgeState::empty(),
                )
                .unwrap(),
            );
        }
        assert!(roots.windows(2).all(|pair| pair[0] == pair[1]));
    }
}

#[test]
fn real_proof_refused_under_wrong_program_key_set_or_route_binding() {
    let key = ml_dsa_65_keygen().unwrap();
    for (mutation, code) in [
        ("program", "sp1_proof_invalid"),
        ("set", "solana_validator_set_mismatch"),
        ("binding", "solana_route_mismatch"),
    ] {
        let (genesis, mut governance, mut ledger) = initial(&key);
        let mut profile = profile();
        match mutation {
            "program" => profile.verifier_program_vkey = format!("0x{}", "01".repeat(32)),
            "set" => profile.solana.as_mut().unwrap().anchor.validator_set_hash = "ef".repeat(32),
            "binding" => profile.solana.as_mut().unwrap().route_binding = "ed".repeat(32),
            _ => unreachable!(),
        }
        governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
        assert!(activate_route(&mut governance, &mut ledger, &profile).accepted);
        let before = ledger.clone();
        let tx = signed_proof(&genesis, &ledger, &profile, &key, SOLANA_DEPOSIT_PROOF, 1);
        let receipt = execute_route_candidate(&genesis, &governance, &mut ledger, tx, 10);
        assert_eq!(receipt.code, code, "{mutation}: {}", receipt.message);
        assert_eq!(ledger, before);
    }
}

#[test]
fn separate_solana_clusters_keep_their_governed_clients() {
    let key = ml_dsa_65_keygen().unwrap();
    let (genesis, mut governance, mut ledger) = initial(&key);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    let first = profile();
    assert!(activate_route(&mut governance, &mut ledger, &first).accepted);
    let mut second = first.clone();
    second.route_id = "solana-devnet-usdc-v1".into();
    let pins = second.solana.as_mut().unwrap();
    pins.genesis_hash = "ce59db5080fc2c6d3bcf7ca90712d3c2e5e6c28f27f0dfbb9953bdb0894c03ab".into();
    pins.route_binding = postfiat_types::solana_deposit_route_binding(
        &genesis.chain_id,
        &genesis_hash(&genesis),
        &second.route_id,
        &pins.genesis_hash,
        &second.vault_address,
    )
    .unwrap();
    let receipt = activate_route(&mut governance, &mut ledger, &second);
    assert!(receipt.accepted, "{}", receipt.message);
    assert!(!activate_route(&mut governance, &mut ledger, &second).accepted);
    let previous = ledger.solana_route.clone();
    let handoff = signed_proof(&genesis, &ledger, &second, &key, SOLANA_HANDOFF_PROOF, 1);
    let receipt = execute_route_candidate(&genesis, &governance, &mut ledger, handoff, 12);
    assert!(receipt.accepted, "{}", receipt.message);
    assert_eq!(ledger.solana_route, previous);
    assert_eq!(
        ledger.additional_solana_routes[&second.profile_hash().unwrap()]
            .client
            .epoch,
        1
    );
}

#[test]
fn governed_solana_revision_keeps_backing_and_retires_the_old_client() {
    let key = ml_dsa_65_keygen().unwrap();
    let (genesis, mut governance, mut ledger) = initial(&key);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    let first = profile();
    assert!(activate_route(&mut governance, &mut ledger, &first).accepted);
    let deposit = signed_proof(&genesis, &ledger, &first, &key, SOLANA_DEPOSIT_PROOF, 1);
    assert!(execute_route_candidate(&genesis, &governance, &mut ledger, deposit, 10).accepted);
    let mut second = first.clone();
    second.route_epoch += 1;
    second.activation_height += 1;
    assert!(!activate_route(&mut governance, &mut ledger, &second).accepted);
    second.solana.as_mut().unwrap().anchor_slot += 1;
    let updated = activate_route(&mut governance, &mut ledger, &second);
    assert!(updated.accepted, "{}", updated.message);
    let old = signed_proof(&genesis, &ledger, &first, &key, SOLANA_DEPOSIT_PROOF, 2);
    assert_eq!(
        execute_route_candidate(&genesis, &governance, &mut ledger, old, 12).code,
        "solana_route_superseded"
    );
    let replay = signed_proof(&genesis, &ledger, &second, &key, SOLANA_DEPOSIT_PROOF, 2);
    assert_eq!(
        execute_route_candidate(&genesis, &governance, &mut ledger, replay, 12).code,
        "duplicate_solana_deposit"
    );
    assert_eq!(ledger.trustlines[0].balance, 5_000_000);
}

#[test]
fn key_only_revision_inherits_the_proved_client() {
    let key = ml_dsa_65_keygen().unwrap();
    let (genesis, mut governance, mut ledger) = initial(&key);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    let first = profile();
    assert!(activate_route(&mut governance, &mut ledger, &first).accepted);
    let handoff = signed_proof(&genesis, &ledger, &first, &key, SOLANA_HANDOFF_PROOF, 1);
    assert!(execute_route_candidate(&genesis, &governance, &mut ledger, handoff, 10).accepted);
    let client = ledger.solana_route.as_ref().unwrap().client.clone();
    assert_ne!(client, first.solana.as_ref().unwrap().anchor);
    let mut next = first.clone();
    next.route_epoch += 1;
    next.activation_height += 1;
    next.verifier_program_vkey = format!("0x{}", "03".repeat(32));
    let mut changed = next.clone();
    changed.token_address = "19".repeat(32);
    assert!(!activate_route(&mut governance, &mut ledger, &changed).accepted);
    let update = activate_route(&mut governance, &mut ledger, &next);
    assert!(update.accepted, "{}", update.message);
    assert_eq!(
        ledger.additional_solana_routes[&next.profile_hash().unwrap()].client,
        client
    );
}

#[cfg(feature = "new-devnet-accounts")]
#[test]
fn solana_proofs_from_an_appointed_everyday_key() {
    use postfiat_crypto_provider::signature::{keygen_from_seed, root_key_from_seeds, sign};
    use postfiat_types::root_accounts::{everyday_context, ChainHash, RootAddress, EVERYDAY};

    let original = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[81; 32]);
    let (mut genesis, mut governance, mut ledger) = initial(&original);
    let root_pair = root_key_from_seeds(&[41; 96]);
    let root = &root_pair.public_key;
    let public = RootAddress::derive(ChainHash::Sha3_384, root.as_slice().try_into().unwrap());
    let key = keygen_from_seed(EVERYDAY, &[61; 32]).unwrap();
    genesis.root_account_hash = Some(ChainHash::Sha3_384);
    let governor = postfiat_rpc_sdk::root_accounts::GovernanceBackup::generate().unwrap();
    genesis.account_governance = Some(postfiat_types::root_accounts::GovernanceRoster {
        members: vec![governor.member("proof-relay".into())],
        threshold: 1,
    });
    let _ = crate::tests::fastpay_account_epoch::registrations::register(&mut genesis).unwrap();
    genesis.validate().unwrap();
    ledger.everyday_key_owners = Some(
        [(
            postfiat_types::root_accounts::everyday_key_fingerprint(&key.public_key),
            postfiat_types::root_accounts::KeyAppointment {
                owner: public.to_string(),
                epoch: 1,
            },
        )]
        .into_iter()
        .collect(),
    );
    ledger.accounts[0].address = public.to_string();
    ledger.accounts[0].public_key_hex = Some(bytes_to_hex(&key.public_key));
    ledger.accounts[0].root_authority = Some(postfiat_types::RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        epochs: vec![postfiat_types::root_accounts::EverydayEpoch {
            rotated_root: None,
            epoch: 1,
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&key.public_key),
            guard: false,
            active_from_height: 1,
            superseded_at_height: None,
        }],
        free_edit: false,
        protection_fees: 0,
        root_public_key_hex: bytes_to_hex(root),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
    });
    let profile = profile();
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    assert!(activate_route(&mut governance, &mut ledger, &profile).accepted);
    for (kind, expected) in [
        (SOLANA_DEPOSIT_PROOF, "invalid_solana_deposit_values"),
        (SOLANA_HANDOFF_PROOF, "accepted"),
    ] {
        let mut tx = signed_proof(&genesis, &ledger, &profile, &original, kind, 1);
        tx.unsigned.source = public.to_string();
        let AssetTransactionOperation::SolanaBridgeProof(op) = &mut tx.unsigned.operation else {
            unreachable!()
        };
        op.submitter = public.to_string();
        tx.algorithm_id = EVERYDAY.algorithm_id().into();
        tx.unsigned.signature_algorithm_id = tx.algorithm_id.clone();
        tx.public_key_hex = bytes_to_hex(&key.public_key);
        tx.signature_hex = "00".repeat(EVERYDAY.signature_len());
        for _ in 0..3 {
            tx.unsigned.fee =
                postfiat_execution::minimum_asset_transaction_fee_for_ledger(&ledger, &tx);
        }
        tx.signature_hex = bytes_to_hex(
            &sign(
                EVERYDAY,
                &key.private_key,
                &everyday_context(1),
                &tx.unsigned.signing_bytes(),
            )
            .unwrap(),
        );
        if kind == SOLANA_HANDOFF_PROOF {
            use postfiat_types::root_accounts::ROOT;
            let mut guarded = ledger.clone();
            let a = guarded.accounts[0].root_authority.as_mut().unwrap();
            a.epochs[0].guard = true;
            a.spending.limit = Some(0);
            let mut trial = guarded.clone();
            let denied = execute_route_candidate(&genesis, &governance, &mut trial, tx.clone(), 10);
            assert_eq!(denied.code, "guard_limit_exceeded");
            assert_eq!(trial, guarded);
            let mut funded = guarded.clone();
            funded.accounts[0]
                .root_authority
                .as_mut()
                .unwrap()
                .spending
                .limit = Some(tx.unsigned.fee);
            let fee_rules =
                asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance)
                    .with_rejected_tx_fee_activation_height(Some(1));
            let failure = |t: &SignedAssetTransaction| {
                Receipt::rejected(
                    asset_transaction_tx_id(t),
                    "insufficient_funds",
                    "relay fee",
                )
            };
            let claim = postfiat_execution::claim_rejected_asset_transaction_fee(
                &genesis,
                &mut trial,
                &tx,
                failure(&tx),
                10,
                fee_rules,
            );
            assert_eq!(claim.fee_charged, 0);
            assert_eq!(trial, guarded);
            let mut fees = funded.clone();
            let claim = postfiat_execution::claim_rejected_asset_transaction_fee(
                &genesis,
                &mut fees,
                &tx,
                failure(&tx),
                10,
                fee_rules,
            );
            assert_eq!(claim.fee_charged, tx.unsigned.fee);
            assert!(
                execute_route_candidate(&genesis, &governance, &mut funded, tx.clone(), 10)
                    .accepted
            );
            assert_eq!(
                funded.accounts[0]
                    .root_authority
                    .as_ref()
                    .unwrap()
                    .spending
                    .used,
                u128::from(tx.unsigned.fee)
            );
            let mut dual = tx.clone();
            dual.unsigned.sequence = guarded.accounts[0]
                .root_authority
                .as_ref()
                .unwrap()
                .root_sequence()
                + 1;
            dual.algorithm_id = ROOT.algorithm_id().into();
            dual.unsigned.signature_algorithm_id = dual.algorithm_id.clone();
            dual.public_key_hex = bytes_to_hex(root);
            dual.signature_hex = "00".repeat(ROOT.signature_len());
            dual.unsigned.everyday_intent = None;
            dual.unsigned.root_business = Some(postfiat_types::RootBusinessAuthorization {
                epoch: 1,
                everyday_approval: Some("00".repeat(EVERYDAY.signature_len())),
            });
            for _ in 0..3 {
                dual.unsigned.fee =
                    postfiat_execution::minimum_asset_transaction_fee_for_ledger(&guarded, &dual);
            }
            let approval = sign(
                EVERYDAY,
                &key.private_key,
                b"postfiat.account.business.approval.v1",
                &dual.unsigned.business_approval_bytes(1),
            )
            .unwrap();
            dual.unsigned
                .root_business
                .as_mut()
                .unwrap()
                .everyday_approval = Some(bytes_to_hex(&approval));
            dual.signature_hex = bytes_to_hex(
                &sign(
                    ROOT,
                    &root_pair.private_key,
                    TX_SIGNATURE_CONTEXT,
                    &dual.unsigned.signing_bytes(),
                )
                .unwrap(),
            );
            if let Some(dir) = std::env::var_os("PFT_TEST_AUTHORITY_FIXTURES") {
                let file =
                    fs::File::create(Path::new(&dir).join("solana_bridge_proof_v1.json")).unwrap();
                serde_json::to_writer(file, &(&genesis, &guarded, 10u64, &tx, &dual, &governance))
                    .unwrap();
            }
            let claim = postfiat_execution::claim_rejected_asset_transaction_fee(
                &genesis,
                &mut trial,
                &dual,
                failure(&dual),
                10,
                fee_rules,
            );
            assert_eq!(claim.fee_charged, dual.unsigned.fee);
            let receipt = execute_route_candidate(&genesis, &governance, &mut guarded, dual, 10);
            assert!(receipt.accepted, "{}", receipt.message);
            eprintln!(
                "PROFILE_ROLE_PAIR\tsolana_bridge_proof_v1\t{}\t{}\t{}",
                denied.code, receipt.code, receipt.accepted
            );
        }
        let before = ledger.clone();
        let receipt = execute_route_candidate(&genesis, &governance, &mut ledger, tx, 10);
        if kind == SOLANA_DEPOSIT_PROOF {
            assert_eq!(ledger, before);
            assert_eq!((receipt.fee_charged, receipt.fee_burned), (0, 0));
        }
        assert_eq!(receipt.code, expected, "{receipt:?}");
        eprintln!(
            "PROFILE_RECEIPT\tsolana_bridge_proof_v1\t{}\t{}\t{}",
            receipt.accepted, receipt.code, receipt.message
        );
    }
    // The handoff is valid for the original Solana client. The archived DP1
    // deposit proof uses the legacy 20-byte recipient format and must be
    // rejected fail-closed on a root-account genesis without crediting.
    assert_eq!(ledger.solana_route.as_ref().unwrap().client.epoch, 1);
    assert!(ledger.trustlines.is_empty());
}

fn safety_profile() -> VaultBridgeRouteProfileV1 {
    let mut candidate = profile();
    candidate.activation_height = 32;
    // Independent py_ecc G2ProofOfPossession.PopProve vectors for scalars 1, 2.
    let pins = candidate.solana.as_mut().unwrap();
    pins.anchor.validator_set_hash =
        "039cb52b2242250d518dda5c5a538af2fabcd923cd2831b86283a1e4d548648f".into();
    pins.anchor.known_key_table_hash =
        "e913ff3506038867e327cf76a160d3bd16c385c68bfe1111a06d8080144da518".into();
    pins.safety = Some(postfiat_types::SolanaIngressSafety {
        ranked_keys_hex: String::new(),
        ranked_pop_hex: concat!(
            "97f1d3a73197d7942695638c4fa9ac0fc3688c4f9774b905a14e3a3f171bac586c55e83ff97a1aeffb3af00adb22c6bb4600000000000000abd367bf7fe788f30632c5d7e92a9958da6164eea2f0cc2d4678a1bcc281f1bede7fc92f5624c84718da7c203f8f69cc016b555c691666c80d48dbebdbb5985eff6618683e563660d926ab2e336376e011717f4d35754ba8cac2b33e0ab21f9a",
            "a572cbea904d67468808c8eb50a9450c9721db309128012543902d0ac358a62ae28f75bb8f1c7c42c39a8c5529bf0f4e1e00000000000000b9c8f3b4acd39eb4a9d1f9bf736202f76db8a1daccd74222b5ca83101fe6fa48c064c81279f3d068ab4cb087a20c317606a9354a75b0960210336f89eca4f7ee2595d5d77ba62d849c55f17fbdce7730766c4d252e5554eb50478ea41e08896e",
        ).into(),
        cumulative_atoms: 500_000_000,
        rolling_atoms: 25_000_000,
        window_blocks: 100,
    });
    candidate
}

fn registered_key_profile() -> VaultBridgeRouteProfileV1 {
    let mut candidate = safety_profile();
    let pins = candidate.solana.as_mut().unwrap();
    pins.genesis_hash = postfiat_types::SOLANA_MAINNET_GENESIS_HASH.into();
    let policy = pins.safety.as_mut().unwrap();
    let pop = std::mem::take(&mut policy.ranked_pop_hex);
    policy.ranked_keys_hex = format!("{}{}", &pop[..112], &pop[304..416]);
    candidate
}

#[test]
fn solana_safety_profile_hash_preserves_legacy_bytes_and_binds_registered_keys() {
    let legacy = safety_profile();
    let preimage = legacy.canonical_preimage().unwrap();
    assert!(!preimage.contains("ranked_keys_hex"));
    assert_eq!(
        serde_json::from_str::<VaultBridgeRouteProfileV1>(&preimage).unwrap(),
        legacy
    );
    assert_eq!(legacy.profile_hash().unwrap(),
        "f5fc90b652d9e17a2c2874ca0eceb160a2dbbc4e3753b7a018e40896b2dd04dd3f9d1b9ac884c01460b8a9f4a4a2ce0c");
    let mut candidate = registered_key_profile();
    let hash = candidate.profile_hash().unwrap();
    assert_eq!(hash,
        "bea008a01702f1a9448fc5d47243e74d4da5bbb370061164ac645c58c09d3f58f19b078a420777becf8730fecb0c9b76");
    let policy = candidate.solana.as_mut().unwrap().safety.as_mut().unwrap();
    policy.ranked_keys_hex.replace_range(..2, "ff");
    assert_ne!(candidate.profile_hash().unwrap(), hash);
}

#[test]
fn governed_mainnet_reanchor_accepts_only_capped_committed_registered_keys() {
    let signer = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[81; 32]);
    let (_, mut governance, mut ledger) = initial(&signer);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    let mut prior = profile();
    prior.solana.as_mut().unwrap().genesis_hash =
        postfiat_types::SOLANA_MAINNET_GENESIS_HASH.into();
    assert!(activate_route(&mut governance, &mut ledger, &prior).accepted);

    let mut next = registered_key_profile();
    next.route_epoch += 1;
    next.activation_height = 6506;
    next.expires_at_height = 10_000;
    let pins = next.solana.as_mut().unwrap();
    pins.anchor.epoch = 1114;
    pins.anchor_slot = pins.anchor.epoch * pins.slots_per_epoch;
    for fault in [
        "identity",
        "duplicate",
        "set",
        "table",
        "missing",
        "cap",
        "window",
        "both",
        "genesis",
    ] {
        let mut bad = next.clone();
        let pins = bad.solana.as_mut().unwrap();
        let policy = pins.safety.as_mut().unwrap();
        let rows = &mut policy.ranked_keys_hex;
        match fault {
            "identity" => rows.replace_range(..96, &format!("c0{}", "00".repeat(47))),
            "duplicate" => {
                let first = rows[..96].to_string();
                rows.replace_range(112..208, &first);
            }
            "set" => pins.anchor.validator_set_hash = "ff".repeat(32),
            "table" => pins.anchor.known_key_table_hash = "ff".repeat(32),
            "missing" => pins.safety = None,
            "cap" => policy.cumulative_atoms += 1,
            "window" => policy.window_blocks = 0,
            "both" => policy.ranked_pop_hex = "01".repeat(152),
            "genesis" => pins.genesis_hash = "01".repeat(32),
            _ => unreachable!(),
        }
        if matches!(fault, "cap" | "window" | "both") {
            // The amendment hash cannot even be constructed for malformed safety.
            assert!(bad.profile_hash().is_err(), "{fault}");
            continue;
        }
        let before = ledger.clone();
        let rejection = activate_route(&mut governance, &mut ledger, &bad);
        assert!(!rejection.accepted, "{fault}");
        if fault == "genesis" {
            assert!(
                rejection.message.contains("Mainnet genesis"),
                "{}",
                rejection.message
            );
        } else if fault == "missing" {
            assert_eq!(
                rejection.message,
                "missing governed Solana limits and BLS proofs of possession"
            );
        }
        assert_eq!(ledger, before);
    }
    let activated = activate_route(&mut governance, &mut ledger, &next);
    assert!(activated.accepted, "{}", activated.message);
    let installed = &ledger.additional_solana_routes[&next.profile_hash().unwrap()];
    assert_eq!(installed.client.epoch, 1114);
    assert_eq!(installed.profile, next);
}

#[test]
fn governed_solana_anchor_requires_every_pop_and_both_commitments() {
    let signer = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[81; 32]);
    let (_, mut governance, ledger) = initial(&signer);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    let mut candidate = profile();
    candidate.activation_height = 32;
    let attempt = |p: &VaultBridgeRouteProfileV1| {
        activate_route(&mut governance.clone(), &mut ledger.clone(), p).accepted
    };
    assert!(!attempt(&candidate));

    let candidate = safety_profile();
    assert!(attempt(&candidate));
    let mut invalid = candidate.clone();
    let rows = &mut invalid
        .solana
        .as_mut()
        .unwrap()
        .safety
        .as_mut()
        .unwrap()
        .ranked_pop_hex;
    let first = rows[112..304].to_owned();
    rows.replace_range(416..608, &first);
    assert!(!attempt(&invalid));
    for field in ["set", "table", "total"] {
        let mut invalid = candidate.clone();
        let anchor = &mut invalid.solana.as_mut().unwrap().anchor;
        match field {
            "set" => anchor.validator_set_hash = "ff".repeat(32),
            "table" => anchor.known_key_table_hash = "ff".repeat(32),
            _ => anchor.total_stake = "101".into(),
        }
        assert!(!attempt(&invalid));
    }
}

#[test]
fn signed_solana_exclusion_enters_the_voted_exit_root_without_arc_recovery() {
    use postfiat_types::{
        GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT, SOLANA_EXCLUSION_PROOF,
    };
    let signer = ml_dsa_65_keygen().unwrap();
    let (mut genesis, mut governance, mut ledger) = initial(&signer);
    genesis.consensus_v2_activation_height = Some(1);
    governance.apply(amendment(SOLANA_ACTIVATION_HEIGHT, 10, 0));
    governance.apply(amendment(
        GOVERNANCE_KIND_BRIDGE_EXIT_ROOT_ACTIVATION_HEIGHT,
        32,
        0,
    ));
    let mut candidate = safety_profile();
    let pins = candidate.solana.as_mut().unwrap();
    pins.route_binding = postfiat_types::solana_deposit_route_binding(
        &genesis.chain_id,
        &genesis_hash(&genesis),
        &candidate.route_id,
        &pins.genesis_hash,
        &candidate.vault_address,
    )
    .unwrap();
    let mut proof = vec![3; 144];
    proof[..8].copy_from_slice(b"PFSOLRC2");
    proof[8..40]
        .copy_from_slice(&postfiat_crypto_provider::hex_to_bytes(&pins.route_binding).unwrap());
    proof[80..88].copy_from_slice(b"PFEXP001");
    proof[88..96].copy_from_slice(&33u64.to_le_bytes());
    let expected = postfiat_types::SolanaDepositExclusion::from_receipt(
        &candidate.vault_address,
        &pins.route_binding,
        &[4; 32],
        &proof,
        33,
    )
    .unwrap();
    assert!(activate_route(&mut governance, &mut ledger, &candidate).accepted);
    let submitter = address_from_public_key(&signer.public_key);
    let tx = signed_asset_transaction_for_test(
        &genesis,
        &ledger,
        &submitter,
        &bytes_to_hex(&signer.public_key),
        &bytes_to_hex(&signer.private_key),
        "solana_bridge_proof_v1",
        1,
        AssetTransactionOperation::SolanaBridgeProof(SolanaProofOperation {
            submitter: submitter.clone(),
            profile_hash: candidate.profile_hash().unwrap(),
            proof_kind: SOLANA_EXCLUSION_PROOF.into(),
            proof,
            public_values: vec![4; 32],
        }),
    );
    let batch = TransactionBatch::new_with_asset_transactions(
        "solana-exclusion",
        Vec::new(),
        Vec::new(),
        vec![tx],
    );
    let receipts = execute_transparent_batch(
        &genesis,
        &governance,
        &mut ledger,
        &batch,
        33,
        AssetExecutionCompatibility::strict()
            .with_pfusdc_arc_recovery_v1_activation_height(None, Some(32)),
    );
    assert!(receipts[0].accepted, "{:?}", receipts[0]);
    let root = crate::batch_snapshot::bridge_exit_root_for_block(
        &genesis,
        &governance,
        &ledger,
        &receipts,
        33,
    )
    .unwrap();
    assert_eq!(root, Some(expected.commitment().unwrap()));
    assert!(ledger.vault_bridge_receipts.is_empty());
}

#[test]
fn account_tx_solana_credits_only_settled_receipts_on_root_chains() {
    let key = ml_dsa_65_keygen().unwrap();
    let (genesis, _, ledger) = initial(&key);
    let mut tx = signed_proof(&genesis, &ledger, &profile(), &key, SOLANA_DEPOSIT_PROOF, 1);
    // Synthetic archived payload. Two credits for one recipient and a held
    // deposit for another, all under one transaction ID.
    let AssetTransactionOperation::SolanaBridgeProof(op) = &mut tx.unsigned.operation else {
        unreachable!()
    };
    let mut journal = vec![0; 235];
    journal[..8].copy_from_slice(b"PFSOLDP3");
    journal[227..231].copy_from_slice(&3u32.to_le_bytes());
    journal[231..235].copy_from_slice(&3u32.to_le_bytes());
    for (id, recipient, amount) in [(1, 11, 100u64), (2, 22, 200), (3, 11, 300)] {
        journal.extend([id; 32]);
        journal.extend([0; 32]);
        journal.extend([recipient; 32]);
        journal.extend(amount.to_le_bytes());
        journal.extend([0; 64]);
    }
    op.public_values = journal;
    let id = asset_transaction_tx_id(&tx);
    let mut block = crate::tests::consensus_history::dummy_block_record(7);
    block.receipt_ids.push(id.clone());
    block.header.receipt_count = 1;
    let batch = TransactionBatch::new_with_asset_transactions("batch-7", vec![], vec![], vec![tx]);
    let archive = BatchArchiveEntry {
        batch_kind: block.header.batch_kind.clone(),
        batch_id: batch.batch_id.clone(),
        payload_hash: String::new(),
        payload_json: serde_json::to_string(&batch).unwrap(),
    };
    let rows = |root, receipt: Option<&Receipt>| {
        let receipts = receipt.into_iter().map(|r| (id.as_str(), r)).collect();
        account_tx_rows_for_transparent_batch(root, &block, &archive, &receipts).unwrap()
    };
    let mut accepted = Receipt::accepted(&id, "accepted");
    accepted
        .bridge_hold_events
        .push(postfiat_types::AssetBridgeHoldReceiptEventV1 {
            hold_key: String::new(),
            asset_id: String::new(),
            recipient: format!("pf{}", "16".repeat(32)),
            amount: 200,
            source_reference: format!("solana_deposit:{}", "02".repeat(32)),
            reason_code: "held".into(),
        });
    let result = rows(true, Some(&accepted));
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].transaction_kind, "solana_bridge_proof_v1");
    assert_eq!(
        result[0].from_address,
        address_from_public_key(&key.public_key)
    );
    let accounts = account_tx_rows_by_account(&result);
    let credits = &accounts[&format!("pf{}", "0b".repeat(32))];
    assert_eq!(credits.len(), 2);
    for (row, index, amount) in [(&credits[0], 0, 100), (&credits[1], 2, 300)] {
        assert_eq!(row.transaction_kind, "solana_deposit");
        assert_eq!(row.tx_id, id);
        assert_eq!(row.fill_index, Some(index));
        assert_eq!((row.amount, row.fee, row.sequence), (amount, 0, 0));
    }
    assert_eq!(rows(false, Some(&accepted)), result[..1]);
    assert_eq!(rows(true, None).len(), 1);
    assert_eq!(
        rows(true, Some(&Receipt::rejected(&id, "duplicate", ""))).len(),
        1
    );
}

mod renewal {
    #[cfg(feature = "new-devnet-accounts")]
    mod switch_regression;
    use super::*;
    use crate::policy::renewal::{prepare, validate};

    fn fixture() -> (Genesis, GovernanceState, GovernanceActionBatch) {
        let g = Genesis::new("postfiat-local");
        let mut s = g.initial_governance();
        s.policy_cutover = Some(postfiat_types::PolicyCutover {
            height: 100,
            parent: "11".repeat(48),
            renewal_disabled: false, payouts_disabled: false,
            pending: Default::default(),
        });
        let profile = registered_key_profile();
        let mut pins = profile.solana.clone().unwrap();
        pins.anchor_slot = pins.slots_per_epoch;
        pins.anchor.epoch = 1;
        s.vault_bridge_route_profiles
            .push(postfiat_types::VaultBridgeRouteProfileRecordV1 {
                schema: String::new(),
                profile_hash: profile.profile_hash().unwrap(),
                profile,
                governance_amendment_id: String::new(),
                authorized_height: 32,
                arc_bootstrap_hash: None,
            });
        let b = prepare(&g, &s, &pins, 132).unwrap();
        validate(&g, &s, &b).unwrap();
        (g, s, b)
    }

    #[test]
    fn full_snapshot_can_cross_one_missed_epoch_only(){
        let (g,s,b)=fixture();
        let profile=&b.vault_bridge_route_profile_activations[0].profile;
        assert_eq!(profile.expires_at_height,132+8192);
        let mut pins=profile.solana.clone().unwrap();
        pins.anchor.epoch+=1;
        pins.anchor_slot+=pins.slots_per_epoch;
        prepare(&g,&s,&pins,132).unwrap();
        pins.anchor_slot+=1;
        assert!(prepare(&g,&s,&pins,132).is_err());
        pins.anchor_slot+=pins.slots_per_epoch-1;
        pins.anchor.epoch+=1;
        assert!(prepare(&g,&s,&pins,132).is_err());
    }

    macro_rules! immutable {
        ($($name:ident => $path:literal),+ $(,)?) => {$(
            #[test]
            fn $name() {
                let (g,s,mut batch)=fixture();
                let a=&mut batch.vault_bridge_route_profile_activations[0];
                let mut data=serde_json::to_value(&a.profile).unwrap();
                let v=data.pointer_mut($path).unwrap();
                *v=match v {
                    serde_json::Value::String(t)=>serde_json::json!(format!("x{t}")),
                    serde_json::Value::Bool(x)=>serde_json::json!(!*x),
                    serde_json::Value::Number(n)=>serde_json::json!(n.as_u64().unwrap()+1),
                    _=>unreachable!()
                };
                a.profile=serde_json::from_value(data).unwrap();
                if let Ok(kind)=postfiat_types::vault_bridge_route_amendment_kind(&a.profile) {
                    a.amendment.kind=kind;
                    a.amendment.value=a.profile.route_epoch;
                    a.amendment.activation_height=a.profile.activation_height;
                }
                assert!(validate(&g,&s,&batch).is_err(),concat!($path," change must be refused"));
            }
        )+};
    }
    immutable! {
        schema=>"/schema", route_id=>"/route_id", asset_id=>"/asset_id", source_chain=>"/source_chain_id",
        vault=>"/vault_address", vault_code=>"/vault_runtime_code_hash", token=>"/token_address",
        token_code=>"/token_runtime_code_hash", verifier=>"/verifier_kind", tier=>"/evidence_tier",
        policy_hash=>"/verifier_policy_hash", program=>"/verifier_program_vkey", encoding=>"/verifier_proof_encoding",
        proof_limit=>"/max_proof_bytes", public_limit=>"/max_public_values_bytes", age=>"/max_snapshot_age_blocks",
        challenge=>"/challenge_window_blocks", gap=>"/max_epoch_gap_blocks", deadline=>"/settle_deadline_blocks",
        bond=>"/min_challenge_bond", attestations=>"/min_attestations", confirmations=>"/minimum_confirmations",
        genesis=>"/solana/genesis_hash", binding=>"/solana/route_binding", shred=>"/solana/shred_version",
        handoff_key=>"/solana/handoff_program_vkey", slots=>"/solana/slots_per_epoch", warmup=>"/solana/epoch_warmup",
        recorder=>"/solana/recorder_program", possession=>"/solana/safety/ranked_pop_hex",
        cumulative=>"/solana/safety/cumulative_atoms", rolling=>"/solana/safety/rolling_atoms",
        window=>"/solana/safety/window_blocks", route_step=>"/route_epoch", activation=>"/activation_height",
        expiry=>"/expires_at_height", anchor_step=>"/solana/anchor/epoch", slot=>"/solana/anchor_slot",
        ranks=>"/solana/safety/ranked_keys_hex", stake=>"/solana/anchor/total_stake",
        set_hash=>"/solana/anchor/validator_set_hash", keys_hash=>"/solana/anchor/known_key_table_hash",
    }

    #[test]
    fn mixed_disabled_and_repeat_renewals_must_be_refused() {
        let (g, mut s, mut b) = fixture();
        let a = b.vault_bridge_route_profile_activations[0].clone();
        let pins = a.profile.solana.as_ref().unwrap();
        assert!(prepare(&g, &s, pins, 131).is_err());
        assert!(prepare(&g, &s, pins, 133).is_err());
        b.amendments.push(a.amendment.clone());
        assert!(validate(&g, &s, &b).is_err());
        b.amendments.clear();
        b.vault_bridge_route_profile_activations[0]
            .profile
            .solana
            .as_mut()
            .unwrap()
            .anchor
            .handoff = Some(postfiat_types::SolanaRankedHandoff {
            predecessor_set_hash: "aa".repeat(32),
            predecessor_key_table_hash: "bb".repeat(32),
            listed_stake: 100,
        });
        assert!(validate(&g, &s, &b).is_err());
        s.policy_cutover.as_mut().unwrap().renewal_disabled = true;
        assert!(prepare(&g, &s, pins, 132).is_err());
        s.policy_cutover.as_mut().unwrap().renewal_disabled = false;
        s.vault_bridge_route_profiles
            .push(postfiat_types::VaultBridgeRouteProfileRecordV1::new(&a, 132).unwrap());
        assert!(prepare(&g, &s, pins, 232).is_err());
    }
}
