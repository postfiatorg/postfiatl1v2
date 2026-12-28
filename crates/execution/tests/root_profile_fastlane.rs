#![cfg(feature = "new-devnet-accounts")]

#[path = "../../types/test_support/validator_registrations.rs"]
mod registrations;

use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_execution::fastswap_bridge::execute_fastlane_deposit_with_compatibility;
use postfiat_types::root_accounts::{
    deposit, everyday_key_fingerprint, ChainHash, EverydayEpoch, KeyAppointment, RootAddress,
    SpendingMeter, EVERYDAY, ROOT,
};
use postfiat_types::*;

#[test]
fn guarded_fastlane_deposit_and_first_retired_block_use_the_root_sequence() {
    let hash = ChainHash::Sha3_384;
    let root = signature::root_key_from_seeds(&[31; 96]);
    let day = signature::keygen_from_seed(EVERYDAY, &[12; 32]).unwrap();
    let address =
        RootAddress::derive(hash, root.public_key.as_slice().try_into().unwrap()).to_string();
    let mut genesis = Genesis::new("fastlane-account-profile");
    genesis.root_account_hash = Some(hash);
    let governor = signature::root_key_from_seeds(&[57; 96]);
    genesis.account_governance = Some(root_accounts::GovernanceRoster {
        members: vec![root_accounts::GovernanceMember {
            id: "governor".into(),
            public_key_hex: bytes_to_hex(&governor.public_key),
        }],
        threshold: 1,
    });
    registrations::register(&mut genesis).unwrap();
    let compatibility =
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(&genesis);
    let mut ledger = LedgerState::new(vec![]);
    let account = ledger.ensure_account(&address);
    account.balance = 10_000;
    account.public_key_hex = Some(bytes_to_hex(&day.public_key));
    account.root_authority = Some(RootAuthority {
        root_public_key_hex: bytes_to_hex(&root.public_key),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
        root_sequence: None,
        spending: SpendingMeter {
            limit: Some(0),
            ..Default::default()
        },
        free_edit: false,
        protection_fees: 0,
        epochs: vec![EverydayEpoch {
            rotated_root: None,
            epoch: 1,
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&day.public_key),
            guard: true,
            active_from_height: 1,
            superseded_at_height: None,
        }],
    });
    ledger.everyday_key_owners = Some(
        [(
            everyday_key_fingerprint(&day.public_key),
            KeyAppointment {
                owner: address.clone(),
                epoch: 1,
            },
        )]
        .into_iter()
        .collect(),
    );
    ledger.everyday_retirement_height = Some(10);
    let native = FastAssetIdV1::native_pft();
    let rule = FastAssetRuleV1 {
        asset_id: native,
        asset_definition_hash: FastAssetDefinitionHashV1::ZERO,
        issuer_address: "native".into(),
        issuer_control_pubkey: vec![1],
        requires_authorization: false,
        freeze_enabled: false,
        clawback_enabled: false,
        fast_lane_enabled: true,
        valid_from_height: 1,
        valid_through_height: 30,
    };
    let domain = FastSwapChainDomainV1 {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: FastSwapOpaqueHashV1(
            postfiat_crypto_provider::hex_to_bytes(&postfiat_execution::genesis_hash(&genesis))
                .unwrap()
                .try_into()
                .unwrap(),
        ),
        protocol_version: 1,
    };
    let committee = FastSwapCommitteeDomainV1 {
        chain: domain.clone(),
        fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
        committee_epoch: 1,
        committee_root: FastSwapCommitteeRootV1([11; 48]),
        validator_count: 6,
        quorum: 5,
    };
    let mut lane = FastLaneStateV1::empty(committee.clone());
    let control_rule = FastAssetRuleV1 {
        asset_id: FastAssetIdV1([13; 48]),
        issuer_address: address.clone(),
        issuer_control_pubkey: day.public_key.clone(),
        freeze_enabled: true,
        clawback_enabled: true,
        ..rule.clone()
    };
    let rule_hash = control_rule.rule_hash().unwrap();
    let asset = control_rule.asset_id;
    lane.asset_rules.insert(rule_hash, control_rule);
    let input = FastObjectKeyV1 {
        object_id: FastObjectIdV1([8; 32]),
        version: 1,
    };
    lane.objects.insert(
        input,
        FastAssetObjectV1 {
            key: input,
            owner_address: Some(address.clone()),
            owner_pubkey: day.public_key.clone(),
            asset_id: asset,
            asset_rule_hash: rule_hash,
            amount_atoms: 10,
            control_state: FastAssetControlStateV1::Spendable,
            origin: FastObjectOriginV1::Deposit {
                deposit_id: FastSwapDepositIdV1([7; 48]),
            },
        },
    );
    let proof = |context: &[u8], body: &[u8], dual: bool| {
        let approval = dual.then(|| {
            signature::sign(
                EVERYDAY,
                &day.private_key,
                context,
                &deposit::signing_bytes(body, 1, true, 0),
            )
            .unwrap()
        });
        let sig = signature::sign(
            ROOT,
            &root.private_key,
            context,
            &deposit::signing_bytes(body, 1, dual, u8::from(dual)),
        )
        .unwrap();
        deposit::DepositWitness {
            epoch: 1,
            root_key: &root.public_key,
            everyday: approval.as_deref(),
            root: &sig,
        }
        .encode_object()
    };
    let registered_committee =
        exercise_issuer_controls(&genesis, &ledger, &domain, &address, &day, &root);
    for dual in [true, false] {
        let primary = if dual {
            day.public_key.clone()
        } else {
            root.public_key.clone()
        };
        for action in [
            FastAssetControlActionV1::Freeze,
            FastAssetControlActionV1::Unfreeze,
            FastAssetControlActionV1::Clawback,
        ] {
            let mut control_lane = lane.clone();
            let held = control_lane.objects.get_mut(&input).unwrap();
            let holder = RootAddress([42; 32]).to_string();
            held.owner_address = Some(holder.clone());
            if action == FastAssetControlActionV1::Unfreeze {
                held.control_state = FastAssetControlStateV1::Frozen {
                    control_certificate_id: FastSwapControlCertificateIdV1([7; 48]),
                };
            }
            let command = FastAssetControlCommandV1 {
                domain: committee.clone(),
                action,
                input,
                issuer_address: address.clone(),
                issuer_control_pubkey: primary.clone(),
                expires_at_height: 25,
                nonce: [1; 32],
            };
            let bytes = command.canonical_bytes().unwrap();
            let mut signed = SignedFastAssetControlCommandV1 {
                command,
                algorithm_id: ROOT.algorithm_id().into(),
                signature: proof(FASTLANE_ASSET_CONTROL_CONTEXT_V1, &bytes, dual),
            };
            let check = |tx: &SignedFastAssetControlCommandV1, h, certified| {
                postfiat_execution::fastswap_asset_control::validate_fast_asset_control_with_accounts(
                    &control_lane,
                    Some(&ledger),
                    tx,
                    h,
                    certified,
                )
            };
            let prepared = check(&signed, if dual { 8 } else { 9 }, false).unwrap();
            assert_eq!(prepared.effects.consumed, vec![input]);
            assert!(prepared.effects.fee_burns.is_empty());
            let outputs = &prepared.effects.created;
            assert_eq!(outputs.len(), 1);
            let output = &outputs[0];
            assert_eq!(
                (
                    output.key.object_id,
                    output.key.version,
                    output.amount_atoms
                ),
                (input.object_id, input.version + 1, 10)
            );
            assert_eq!(
                output.owner_address.as_deref(),
                Some(if action == FastAssetControlActionV1::Clawback {
                    address.as_str()
                } else {
                    holder.as_str()
                })
            );
            assert_eq!(
                matches!(output.control_state, FastAssetControlStateV1::Frozen { .. }),
                action == FastAssetControlActionV1::Freeze
            );
            assert_eq!(check(&signed, 8, false).is_ok(), dual);
            assert_eq!(check(&signed, 9, false).is_ok(), !dual);
            if dual {
                assert!(check(&signed, 8, true).is_ok());
                assert!(check(&signed, 10, true).is_err());
            }
            signed.command.nonce[0] ^= 1;
            assert!(check(&signed, 8, false).is_err());
        }
        let intent = FastLaneExitIntentV1 {
            committee: committee.clone(),
            owner_address: address.clone(),
            owner_pubkey: primary,
            inputs: vec![input],
            asset_id: asset,
            asset_rule_hash: rule_hash,
            amount_atoms: 10,
            destination_address: address.clone(),
            nonce: [2; 32],
        };
        let body = intent.canonical_bytes().unwrap();
        let mut exit = SignedFastLaneExitIntentV1 {
            intent,
            algorithm_id: ROOT.algorithm_id().into(),
            signature: proof(FASTLANE_EXIT_CONTEXT_V1, &body, dual),
        };
        let check = |tx: &SignedFastLaneExitIntentV1, h| {
            postfiat_execution::fastswap_bridge::validate_fastlane_exit_at_height(
                &lane,
                Some(&ledger),
                tx,
                Some(h),
            )
        };
        assert_eq!(check(&exit, 9).is_ok(), dual);
        assert_eq!(check(&exit, 10).is_ok(), !dual);
        if dual {
            let effects = check(&exit, 9).unwrap();
            let mut settled = lane.clone();
            postfiat_execution::fastswap_bridge::apply_fastlane_exit(&mut settled, &effects)
                .unwrap();
            assert!(settled.objects.is_empty());
            assert!(
                postfiat_execution::fastswap_bridge::validate_applied_fastlane_exit(
                    &settled,
                    Some(&ledger),
                    &exit,
                    &effects
                )
                .is_ok()
            );
        }
        exit.intent.amount_atoms -= 1;
        assert!(check(&exit, 10).is_err());
    }
    let sign_deposit = |sequence, dual, fee_pft| {
        let body = FastLaneDepositV1 {
            everyday_intent: None,
            domain: domain.clone(),
            source_address: address.clone(),
            source_pubkey: if dual {
                day.public_key.clone()
            } else {
                root.public_key.clone()
            },
            sequence,
            fee_pft,
            destination_owner_pubkey: day.public_key.clone(),
            destination_holder_permit_id: None,
            asset_id: native,
            asset_rule_hash: rule.rule_hash().unwrap(),
            amount_atoms: 100,
            nonce: [sequence as u8; 32],
        };
        let bytes = body.signing_bytes().unwrap();
        let day_sig = dual.then(|| {
            signature::sign(
                EVERYDAY,
                &day.private_key,
                deposit::CONTEXT,
                &deposit::signing_bytes(&bytes, 1, true, 0),
            )
            .unwrap()
        });
        let root_sig = signature::sign(
            ROOT,
            &root.private_key,
            deposit::CONTEXT,
            &deposit::signing_bytes(&bytes, 1, dual, u8::from(dual)),
        )
        .unwrap();
        let signature = deposit::DepositWitness {
            epoch: 1,
            root_key: &root.public_key,
            everyday: day_sig.as_deref(),
            root: &root_sig,
        }
        .encode();
        SignedFastLaneDepositV1 {
            deposit: body,
            algorithm_id: ROOT.algorithm_id().into(),
            signature,
        }
    };
    let apply = |ledger: &mut LedgerState, tx: &SignedFastLaneDepositV1, height| {
        execute_fastlane_deposit_with_compatibility(
            ledger,
            tx,
            &domain,
            &rule,
            height,
            compatibility,
        )
    };
    let signed = |sequence, dual| sign_deposit(sequence, dual, 500);
    let both = signed(2, true);
    let receipt_id = |signed: &SignedFastLaneDepositV1| {
        FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::Deposit {
                signed: signed.clone(),
            },
        }
        .tx_id()
        .unwrap()
    };
    let mut parent = ledger.clone();
    parent.fastswap_committees.push(registered_committee);
    parent.fast_lane_asset_rules.push(rule.clone());
    use postfiat_execution::fastlane_primary::{
        deposit_floor_v1, execute_fastlane_primary_transaction_with_compatibility as execute,
    };
    use postfiat_execution::fastswap_bridge::FastLaneBridgeError;
    let v1 = compatibility.with_fee_schedule_v1_activation_height(Some(8));
    let wrap = |signed| FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::Deposit { signed },
    };
    let bytes = |tx: &FastLanePrimaryTransactionV1| serde_json::to_vec(tx).unwrap().len() as u64;
    for (sample, dual, height, signature_fee) in [
        (both.clone(), true, 8, 129),
        (signed(2, false), false, 10, 128),
    ] {
        let size = bytes(&wrap(sample));
        let floor = size.div_ceil(512) + signature_fee + 10;
        if dual {
            assert_eq!(floor, 268, "signed deposit of {size} bytes");
        }
        for fee in [floor - 1, floor] {
            let deposit = sign_deposit(2, dual, fee);
            let mut direct = parent.clone();
            let result = execute_fastlane_deposit_with_compatibility(
                &mut direct,
                &deposit,
                &domain,
                &rule,
                height,
                v1,
            );
            let tx = wrap(deposit);
            assert_eq!(bytes(&tx), size);
            assert_eq!(deposit_floor_v1(&tx), Some(floor));
            let mut state = parent.clone();
            let receipt = execute(&mut state, &tx, height, v1);
            assert_eq!(receipt.minimum_fee, floor);
            if fee < floor {
                assert_eq!(result, Err(FastLaneBridgeError::InsufficientFee));
                assert_eq!(receipt.code, "fee_too_low");
                assert_eq!(receipt.fee_burned, 0);
                assert_eq!(state, parent);
            } else {
                assert!(result.unwrap().accepted);
                assert!(receipt.accepted, "{}", receipt.code);
                assert_eq!((receipt.fee_charged, receipt.fee_burned), (floor, floor));
                assert_eq!(state.account(&address).unwrap().balance, 9_900 - floor);
            }
            assert_eq!(direct, state);
        }
    }
    check_everyday_intents(&genesis, &parent, &day, &address, &both.deposit);
    let owned_deposit = OwnedDepositV1 {
        everyday_intent: None,
        domain: domain.clone(),
        source_address: address.clone(),
        source_pubkey: day.public_key.clone(),
        sequence: 1,
        fee_pft: 500,
        destination_owner_pubkey: day.public_key.clone(),
        asset: "PFT".into(),
        amount_atoms: 100,
        valid_through_height: 12,
        nonce: [5; 32],
    };
    let owned_body = owned_deposit.signing_bytes().unwrap();
    let owned_ctx = root_accounts::everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1);
    let everyday_sig =
        signature::sign(EVERYDAY, &day.private_key, &owned_ctx, &owned_body).unwrap();
    let root_tail = signature::sign(ROOT, &root.private_key, &owned_ctx, &owned_body).unwrap();
    let mut everyday_plus_root = everyday_sig.clone();
    everyday_plus_root.extend_from_slice(&root_tail);
    let owned_everyday_only = SignedOwnedDepositV1 {
        deposit: owned_deposit.clone(),
        signature: everyday_sig,
        algorithm_id: EVERYDAY.algorithm_id().into(),
    };
    let mut root_only_deposit = owned_deposit.clone();
    root_only_deposit.sequence = 2;
    let root_only_body = root_only_deposit.signing_bytes().unwrap();
    let root_only_witness =
        deposit::DepositWitness::decode_object(&proof(deposit::CONTEXT, &root_only_body, true))
            .unwrap()
            .encode();
    let owned_root_only = SignedOwnedDepositV1 {
        deposit: root_only_deposit,
        signature: root_only_witness,
        algorithm_id: ROOT.algorithm_id().into(),
    };
    let owned = SignedOwnedDepositV1 {
        deposit: owned_deposit,
        signature: everyday_plus_root,
        algorithm_id: EVERYDAY.algorithm_id().into(),
    };
    let to_primary = |operation| FastLanePrimaryTransactionV1 { operation };
    let root_tx = to_primary(FastLanePrimaryOperationV1::OwnedDeposit {
        signed: owned_root_only.clone(),
    });
    assert_eq!(
        deposit_floor_v1(&root_tx),
        Some(bytes(&root_tx).div_ceil(512) + 129 + 10)
    );
    let guarded = to_primary(FastLanePrimaryOperationV1::OwnedDeposit {
        signed: owned.clone(),
    });
    let mut legacy_state = parent.clone();
    let legacy = execute(&mut legacy_state, &guarded, 8, v1);
    let bytes_before = serde_json::to_vec(&(&legacy, &legacy_state)).unwrap();
    assert!(legacy.accepted, "{legacy:?}");
    assert_eq!(legacy.minimum_fee, bytes(&guarded).div_ceil(512) + 10 + 10);
    let mut before = parent.clone();
    let receipt = execute(
        &mut before,
        &guarded,
        8,
        v1.with_fee_schedule_v2_activation_height(Some(9)),
    );
    assert_eq!(
        bytes_before,
        serde_json::to_vec(&(receipt, before)).unwrap()
    );
    let v2 = v1.with_fee_schedule_v2_activation_height(Some(8));
    let corrected = execute(&mut parent.clone(), &guarded, 8, v2);
    assert!(corrected.accepted, "{corrected:?}");
    assert_eq!(
        corrected.minimum_fee,
        bytes(&guarded).div_ceil(512) + 129 + 10
    );
    let mut low = owned.clone();
    low.deposit.fee_pft = 350;
    let body = low.deposit.signing_bytes().unwrap();
    low.signature = signature::sign(EVERYDAY, &day.private_key, &owned_ctx, &body).unwrap();
    low.signature
        .extend(signature::sign(ROOT, &root.private_key, &owned_ctx, &body).unwrap());
    let low = to_primary(FastLanePrimaryOperationV1::OwnedDeposit { signed: low });
    let low_floor = bytes(&low).div_ceil(512) + 129 + 10;
    assert!(execute(&mut parent.clone(), &low, 8, v1).accepted);
    let mut unchanged = parent.clone();
    let refused = execute(&mut unchanged, &low, 8, v2);
    assert_eq!(refused.code, "fee_too_low");
    assert_eq!((refused.minimum_fee, refused.fee_burned), (low_floor, 0));
    assert_eq!(unchanged, parent);
    let single = to_primary(FastLanePrimaryOperationV1::OwnedDeposit {
        signed: owned_everyday_only.clone(),
    });
    for tx in [single, root_tx, wrap(both.clone())] {
        assert_eq!(
            postfiat_execution::fastlane_primary::deposit_floor_for_schedule(&tx, true),
            deposit_floor_v1(&tx)
        );
    }
    let mut wrong_owned = owned.clone();
    wrong_owned.deposit.amount_atoms += 1;
    let mut wrong_lane = both.clone();
    wrong_lane.deposit.amount_atoms += 1;
    // R1: guarded OwnedDeposit refuses everyday-only AND root-only; accepts everyday + root tail.
    for (label, bad_op) in [
        (
            "owned-deposit-everyday-only",
            FastLanePrimaryOperationV1::OwnedDeposit {
                signed: owned_everyday_only,
            },
        ),
        (
            "owned-deposit-root-only",
            FastLanePrimaryOperationV1::OwnedDeposit {
                signed: owned_root_only,
            },
        ),
    ] {
        let mut applied = parent.clone();
        let rejected = postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(
            &mut applied,
            &to_primary(bad_op),
            8,
            compatibility,
        );
        assert!(!rejected.accepted, "{label}");
        assert_eq!((rejected.fee_burned, rejected.fee_charged), (0, 0));
        assert_eq!(applied, parent);
    }
    for (label, valid, invalid, expected_seq, expected_root_seq) in [
        (
            "deposit",
            FastLanePrimaryOperationV1::Deposit {
                signed: both.clone(),
            },
            FastLanePrimaryOperationV1::Deposit { signed: wrong_lane },
            0u64,
            2u64,
        ),
        (
            "owned-deposit",
            FastLanePrimaryOperationV1::OwnedDeposit { signed: owned },
            FastLanePrimaryOperationV1::OwnedDeposit {
                signed: wrong_owned,
            },
            1u64,
            1u64,
        ),
    ] {
        let (valid, invalid) = (to_primary(valid), to_primary(invalid));
        let height = 8;
        let mut applied = parent.clone();
        let execute = |state: &mut LedgerState, tx| {
            postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(state, tx, height, compatibility)
        };
        let rejected = execute(&mut applied, &invalid);
        assert!(!rejected.accepted, "{label}");
        assert_eq!((rejected.fee_burned, rejected.fee_charged), (0, 0));
        assert_eq!(applied, parent);
        let receipt = execute(&mut applied, &valid);
        assert!(receipt.accepted, "{label}: {receipt:?}");
        assert_eq!((receipt.fee_burned, receipt.fee_charged), (500, 500));
        let payer = applied.account(&address).unwrap();
        assert_eq!(
            payer.balance,
            parent.account(&address).unwrap().balance - 600
        );
        assert_eq!(payer.sequence, expected_seq);
        assert_eq!(
            payer.root_authority.as_ref().unwrap().root_sequence(),
            expected_root_seq
        );
        if let Some(dir) = std::env::var_os("PFT_TEST_FASTLANE_FIXTURES") {
            let file =
                std::fs::File::create(std::path::PathBuf::from(dir).join(format!("{label}.json")))
                    .unwrap();
            serde_json::to_writer(file, &(&genesis, &parent, height, &valid, &invalid)).unwrap();
        }
    }
    let id = receipt_id(&both);
    let mut different_witness = both.clone();
    *different_witness.signature.last_mut().unwrap() ^= 1;
    assert_eq!(id, receipt_id(&different_witness));
    assert_ne!(id, receipt_id(&signed(2, false)));
    let prior = ledger.clone();
    assert!(apply(&mut ledger, &different_witness, 9).is_err());
    assert_eq!(ledger, prior);
    let before = ledger.clone();
    assert!(apply(&mut ledger, &signed(2, false), 9).is_err());
    assert_eq!(ledger, before);
    let applied = apply(&mut ledger, &both, 9).unwrap();
    assert!(applied.accepted);
    assert_eq!(
        applied.deposit_id.0,
        hash.object_digest(b"postfiat.fastlane-deposit.v2", &id.0)
    );
    let before = ledger.clone();
    assert!(apply(&mut ledger, &signed(3, true), 10).is_err());
    assert_eq!(ledger, before);
    assert!(apply(&mut ledger, &signed(3, false), 10).unwrap().accepted);
    let source = ledger.account(&address).unwrap();
    assert_eq!(source.balance, 8800);
    assert_eq!(source.sequence, 0);
    assert_eq!(source.root_authority.as_ref().unwrap().root_sequence(), 3);
    assert_eq!(ledger.fast_lane_deposit_receipts.len(), 2);
}

fn check_everyday_intents(
    genesis: &Genesis,
    parent: &LedgerState,
    key: &postfiat_crypto_provider::signature::SignatureKeyPair,
    source: &str,
    deposit: &FastLaneDepositV1,
) {
    use postfiat_execution::{
        execute_payment_v2_with_compatibility, execute_transfer_with_compatibility,
        payment_v2_tx_id, transfer_tx_id, AssetExecutionCompatibility,
    };
    use postfiat_types::root_accounts::{everyday_context, everyday_lane_context, EverydayIntent};
    let intent = EverydayIntent {
        chain_hash: genesis.root_account_hash.unwrap(),
        epoch: 1,
    };
    let mut state = parent.clone();
    let authority = state
        .account_mut(source)
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap();
    authority.epochs[0].guard = false;
    authority.spending.limit = None;
    let rules = AssetExecutionCompatibility::strict().with_account_profile(genesis);
    let sign = |domain: &[u8], body: &[u8]| {
        signature::sign(EVERYDAY, &key.private_key, domain, body).unwrap()
    };
    let unsigned = UnsignedTransfer {
        everyday_intent: Some(intent),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(genesis),
        protocol_version: genesis.protocol_version,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: "transparent_transfer".into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: source.into(),
        to: source.into(),
        amount: 1,
        fee: 500,
        sequence: 1,
        orchard_deposit_binding: None,
    };
    let transfer = || SignedTransfer {
        unsigned: unsigned.clone(),
        algorithm_id: EVERYDAY.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&key.public_key),
        signature_hex: bytes_to_hex(&sign(&everyday_context(1), &unsigned.signing_bytes())),
    };
    let a = transfer();
    let b = transfer();
    assert_ne!(a.signature_hex, b.signature_hex);
    assert_eq!(transfer_tx_id(&a), transfer_tx_id(&b));
    for tx in [a, b] {
        let receipt =
            execute_transfer_with_compatibility(genesis, &mut state.clone(), &tx, 8, rules);
        assert!(receipt.accepted, "{receipt:?}");
    }
    let mut payment: UnsignedPaymentV2 = serde_json::from_value({
        let mut value = serde_json::to_value(unsigned).unwrap();
        value["transaction_kind"] = "payment_v2".into();
        value
    })
    .unwrap();
    let signed_payment = |unsigned: &UnsignedPaymentV2| SignedPaymentV2 {
        unsigned: unsigned.clone(),
        algorithm_id: EVERYDAY.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&key.public_key),
        signature_hex: bytes_to_hex(&sign(&everyday_context(1), &unsigned.signing_bytes())),
    };
    let a = signed_payment(&payment);
    let b = signed_payment(&payment);
    assert_ne!(a.signature_hex, b.signature_hex);
    assert_eq!(payment_v2_tx_id(&a), payment_v2_tx_id(&b));
    for tx in [&a, &b] {
        let receipt =
            execute_payment_v2_with_compatibility(genesis, &mut state.clone(), tx, 8, rules);
        assert!(receipt.accepted, "{receipt:?}");
    }
    payment.everyday_intent.as_mut().unwrap().epoch += 1;
    let stale = signed_payment(&payment);
    assert_ne!(payment_v2_tx_id(&a), payment_v2_tx_id(&stale));
    let mut scratch = state.clone();
    let refused = execute_payment_v2_with_compatibility(genesis, &mut scratch, &stale, 8, rules);
    assert!(!refused.accepted);
    let claim = postfiat_execution::claim_rejected_payment_v2_fee(
        genesis,
        &mut scratch,
        &stale,
        refused,
        8,
        rules.with_rejected_tx_fee_activation_height(Some(1)),
    );
    assert_eq!(claim.fee_charged, 0);
    assert_eq!(scratch, state);

    let mut deposit = deposit.clone();
    deposit.everyday_intent = Some(intent);
    deposit.sequence = 1;
    let owned = OwnedDepositV1 {
        everyday_intent: Some(intent),
        domain: deposit.domain.clone(),
        source_address: source.into(),
        source_pubkey: key.public_key.clone(),
        sequence: 1,
        fee_pft: 500,
        destination_owner_pubkey: key.public_key.clone(),
        asset: "PFT".into(),
        amount_atoms: 100,
        valid_through_height: 12,
        nonce: [4; 32],
    };
    for is_owned in [false, true] {
        let primary = || {
            let operation = if is_owned {
                FastLanePrimaryOperationV1::OwnedDeposit {
                    signed: SignedOwnedDepositV1 {
                        deposit: owned.clone(),
                        algorithm_id: EVERYDAY.algorithm_id().into(),
                        signature: sign(
                            &everyday_lane_context(OWNED_DEPOSIT_CONTEXT_V1, 1),
                            &owned.signing_bytes().unwrap(),
                        ),
                    },
                }
            } else {
                FastLanePrimaryOperationV1::Deposit {
                    signed: SignedFastLaneDepositV1 {
                        deposit: deposit.clone(),
                        algorithm_id: EVERYDAY.algorithm_id().into(),
                        signature: sign(
                            &everyday_lane_context(FASTLANE_DEPOSIT_CONTEXT_V1, 1),
                            &deposit.signing_bytes().unwrap(),
                        ),
                    },
                }
            };
            FastLanePrimaryTransactionV1 { operation }
        };
        let a = primary();
        let b = primary();
        assert_ne!(a, b);
        assert_eq!(a.tx_id().unwrap(), b.tx_id().unwrap());
        for tx in [a, b] {
            let receipt = postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility(
                &mut state.clone(), &tx, 8, rules);
            assert!(receipt.accepted, "{receipt:?}");
        }
    }
}

fn check_certificate_fee(
    ledger: &LedgerState,
    transaction: &FastLanePrimaryTransactionV1,
    height: u64,
    rules: postfiat_execution::AssetExecutionCompatibility,
    issuer_fee: u64,
) {
    use postfiat_crypto_provider::{
        ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context, ML_DSA_65_SIGNATURE_BYTES,
    };
    use postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility as apply;
    let key = ml_dsa_65_keygen_from_seed(&[89; 32]);
    let payer = fee_payer_address_v1(Some(ChainHash::Sha3_384), &key.public_key);
    let mut parent = ledger.clone();
    parent.ensure_account(&payer).balance = 1_000_000;
    let mut legacy = parent.clone();
    let old = apply(&mut legacy, transaction, height, rules);
    assert!(old.accepted, "{old:?}");
    assert!(!serde_json::to_string(transaction)
        .unwrap()
        .contains("submission_fee"));
    let mut before = parent.clone();
    let pre = apply(
        &mut before,
        transaction,
        height,
        rules.with_fee_schedule_v1_activation_height(Some(height + 1)),
    );
    assert_eq!(
        serde_json::to_vec(&(pre, &before)).unwrap(),
        serde_json::to_vec(&(&old, &legacy)).unwrap()
    );
    let active = rules.with_fee_schedule_v1_activation_height(Some(height));
    let mut trial = parent.clone();
    let mut paid = transaction.clone();
    let mut sign = |amount| {
        *paid.operation.submission_fee_slot().unwrap() = Some(FastLaneSubmissionFeeV1 {
            fee_payer: payer.clone(),
            sequence: 1,
            fee_pft: amount,
            public_key_hex: bytes_to_hex(&key.public_key),
            signature_hex: String::new(),
        });
        let signature = ml_dsa_65_sign_with_context(
            &key.private_key,
            &paid.submission_fee_signing_bytes().unwrap(),
            FASTLANE_SUBMISSION_FEE_CONTEXT_V1,
        )
        .unwrap();
        assert_eq!(signature.len(), ML_DSA_65_SIGNATURE_BYTES);
        paid.operation
            .submission_fee_slot()
            .unwrap()
            .as_mut()
            .unwrap()
            .signature_hex = bytes_to_hex(&signature);
        paid.clone()
    };
    let quote = |tx: &FastLanePrimaryTransactionV1| {
        1 + 16 * 5 + 10 + issuer_fee + (serde_json::to_vec(tx).unwrap().len() as u64).div_ceil(512)
    };
    let floor = quote(&sign(999));
    let exact = sign(floor);
    assert_eq!(quote(&exact), floor);
    assert_ne!(exact.tx_id(), transaction.tx_id());
    for tx in [transaction, &sign(0), &sign(floor - 1)] {
        let r = apply(&mut trial, tx, height, active);
        assert_eq!(r.code, "fee_too_low");
        assert_eq!((r.fee_charged, r.fee_burned), (0, 0));
        assert_eq!(trial, parent);
    }
    let mut tampered = exact.clone();
    tampered
        .operation
        .submission_fee_slot()
        .unwrap()
        .as_mut()
        .unwrap()
        .fee_pft += 1;
    assert_eq!(
        apply(&mut trial, &tampered, height, active).code,
        "bad_signature"
    );
    assert_eq!(trial, parent);
    let r = apply(&mut trial, &exact, height, active);
    assert!(r.accepted, "{r:?}");
    assert_eq!(r.minimum_fee, floor);
    assert_eq!(
        (r.fee_charged, r.fee_burned),
        (floor + old.fee_burned, floor + old.fee_burned)
    );
    let sponsor = legacy.account_mut(&payer).unwrap();
    sponsor.balance -= floor;
    sponsor.sequence += 1;
    sponsor.public_key_hex = Some(bytes_to_hex(&key.public_key));
    assert_eq!(trial, legacy);
    assert_eq!(
        apply(&mut trial, &exact, height, active).code,
        "bad_sequence"
    );
    assert_eq!(trial, legacy);
}

fn exercise_issuer_controls(
    genesis: &Genesis,
    base: &LedgerState,
    chain: &FastSwapChainDomainV1,
    issuer: &str,
    day: &signature::SignatureKeyPair,
    root: &signature::SignatureKeyPair,
) -> FastSwapCommitteeV1 {
    use postfiat_crypto_provider::hex_to_bytes;
    use postfiat_execution::fastlane_primary::execute_fastlane_primary_transaction_with_compatibility as apply;
    use postfiat_types::validator_profile::ACTIVE;
    use FastLaneControlActionV1 as Action;
    let mut ledger = base.clone();
    let keys: Vec<_> = (0..6)
        .map(|i| signature::keygen_from_seed(ACTIVE, &[33 + i; 32]).unwrap())
        .collect();
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: chain.clone(),
            committee_epoch: 1,
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
            validator_count: 6,
            quorum: 5,
            committee_root: FastSwapCommitteeRootV1::ZERO,
        },
        validators: keys
            .iter()
            .enumerate()
            .map(|(i, k)| FastSwapValidatorV1 {
                validator_id: format!("validator-{i}"),
                public_key: k.public_key.clone(),
            })
            .collect(),
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    ledger.fastswap_committees.push(committee.clone());
    // A committee-certified exit pays the recorded beneficiary, including a guarded account.
    let native = FastAssetIdV1::native_pft();
    let claim = FastLaneExitClaimV1 {
        exit_claim_id: FastSwapExitClaimIdV1([8; 48]),
        committee: committee.domain.clone(),
        owner_address: Some(issuer.into()),
        owner_pubkey: day.public_key.clone(),
        destination_address: issuer.into(),
        asset_id: native,
        asset_rule_hash: FastAssetRuleHashV1([7; 48]),
        amount_atoms: 10,
    };
    let effects = FastLaneExitEffectsV1 {
        exit_id: FastLaneExitIdV1([4; 48]),
        consumed: vec![FastObjectKeyV1 {
            object_id: FastObjectIdV1([3; 32]),
            version: 1,
        }],
        claim: claim.clone(),
    };
    let digest = effects.digest().unwrap();
    let votes = keys
        .iter()
        .enumerate()
        .take(5)
        .map(|(index, key)| {
            let mut vote = FastLaneExitVoteV1 {
                committee: committee.domain.clone(),
                exit_id: effects.exit_id,
                effects_digest: digest,
                validator_id: committee.validators[index].validator_id.clone(),
                signature: vec![],
            };
            vote.signature = signature::sign(
                ACTIVE,
                &key.private_key,
                FASTLANE_EXIT_VOTE_CONTEXT_V1,
                &vote.signing_bytes().unwrap(),
            )
            .unwrap();
            vote
        })
        .collect();
    let redeem = SignedFastLaneRedeemV1 {
        claim,
        exit_effects_qc: FastLaneExitCertificateV1 { effects, votes },
    };
    let mut redirect = redeem.clone();
    redirect.claim.destination_address = RootAddress([33; 32]).to_string();
    let transaction = |signed| FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::Redeem {
            submission_fee: None,
            signed,
        },
    };
    let (valid, invalid) = (transaction(redeem), transaction(redirect));
    let mut parent = ledger.clone();
    parent.fast_lane_reserves.push(FastLaneReserveBalanceV1 {
        asset_id: native,
        amount_atoms: 10,
    });
    let mut trial = parent.clone();
    let rules =
        postfiat_execution::AssetExecutionCompatibility::strict().with_account_profile(genesis);
    check_certificate_fee(&parent, &valid, 8, rules, 0);
    let refused = apply(&mut trial, &invalid, 8, rules);
    assert!(!refused.accepted);
    assert_eq!((refused.fee_burned, refused.fee_charged), (0, 0));
    assert_eq!(trial, parent);
    let receipt = apply(&mut trial, &valid, 8, rules);
    assert!(receipt.accepted, "{receipt:?}");
    assert_eq!((receipt.fee_charged, receipt.fee_burned), (0, 0));
    let mut expected = parent.account(issuer).unwrap().clone();
    expected.balance += 10;
    assert_eq!(trial.account(issuer), Some(&expected));
    assert_eq!(trial.fast_lane_reserves[0].amount_atoms, 0);
    let settled = trial.clone();
    let repeat = apply(&mut trial, &valid, 8, rules);
    assert!(!repeat.accepted);
    assert_eq!(repeat.fee_charged, 0);
    assert_eq!(trial, settled);
    // The original ML-DSA-87 exit also pays exactly once after rotation.
    let mut rotated = parent.clone();
    let mut lane = FastLaneStateV1::empty(committee.domain.clone());
    let FastLanePrimaryOperationV1::Redeem { signed, .. } = &valid.operation else {
        unreachable!()
    };
    lane.exit_claims
        .insert(signed.claim.exit_claim_id, signed.claim.clone());
    let checkpoint = postfiat_execution::fastswap_checkpoint::build_fastlane_checkpoint(
        &lane, &rotated, None, 1,
    )
    .unwrap();
    let votes = keys
        .iter()
        .take(5)
        .enumerate()
        .map(|(i, k)| {
            let mut vote = FastLaneCheckpointVoteV1 {
                checkpoint: checkpoint.clone(),
                validator_id: committee.validators[i].validator_id.clone(),
                signature: vec![],
            };
            vote.signature = signature::sign(
                ACTIVE,
                &k.private_key,
                FASTLANE_CHECKPOINT_CONTEXT_V1,
                &vote.signing_bytes().unwrap(),
            )
            .unwrap();
            vote
        })
        .collect();
    let certificate = FastLaneCheckpointCertificateV1 { votes };
    let anchor = FastLanePrimaryTransactionV1 {
        operation: FastLanePrimaryOperationV1::AnchorCheckpoint {
            submission_fee: None,
            certificate: certificate.clone(),
        },
    };
    check_certificate_fee(&rotated, &anchor, 8, rules, 0);
    let anchor_receipt = apply(&mut rotated, &anchor, 8, rules);
    assert!(anchor_receipt.accepted, "{anchor_receipt:?}");
    let mut successor = committee.clone();
    successor.domain.committee_epoch += 1;
    successor.validators[0].public_key = signature::keygen_from_seed(ACTIVE, &[77; 32])
        .unwrap()
        .public_key;
    successor.domain.committee_root = successor.computed_root().unwrap();
    postfiat_execution::fastswap_control::register_fastswap_committee(
        &mut rotated,
        successor,
        Some(&certificate),
    )
    .unwrap();
    assert!(!apply(&mut rotated, &invalid, 9, rules).accepted);
    assert!(apply(&mut rotated, &valid, 9, rules).accepted);
    assert_eq!(rotated.account(issuer), Some(&expected));
    let paid = rotated.clone();
    assert!(!apply(&mut rotated, &valid, 10, rules).accepted);
    assert_eq!(rotated, paid);
    if let Some(dir) = std::env::var_os("PFT_TEST_FASTLANE_FIXTURES") {
        let file =
            std::fs::File::create(std::path::PathBuf::from(dir).join("redeem.json")).unwrap();
        serde_json::to_writer(file, &(genesis, &parent, 8, &valid, &invalid)).unwrap();
    }
    let mut definition = AssetDefinition::new(&chain.chain_id, issuer, "AUTH", 1, 6).unwrap();
    definition.requires_authorization = true;
    let asset_id = FastAssetIdV1(
        hex_to_bytes(&definition.asset_id)
            .unwrap()
            .try_into()
            .unwrap(),
    );
    let rule = FastAssetRuleV1 {
        asset_id,
        asset_definition_hash: postfiat_execution::fastswap_bridge::asset_definition_hash(
            &definition,
        )
        .unwrap(),
        issuer_address: issuer.into(),
        issuer_control_pubkey: day.public_key.clone(),
        requires_authorization: true,
        freeze_enabled: false,
        clawback_enabled: false,
        fast_lane_enabled: true,
        valid_from_height: 2,
        valid_through_height: 40,
    };
    ledger.asset_definitions.push(definition);
    let mut permit = FastHolderPermitV1 {
        permit_id: FastHolderPermitIdV1::ZERO,
        asset_id,
        owner_pubkey: day.public_key.clone(),
        recovery_address: Some(issuer.into()),
        valid_from_height: 5,
        valid_through_height: 20,
        consensus_receipt_digest: FastSwapOpaqueHashV1([31; 48]),
    };
    permit.permit_id = permit.computed_id().unwrap();
    let rules = postfiat_execution::AssetExecutionCompatibility::strict()
        .with_asset_gate_v1_activation_height(Some(1))
        .with_account_profile(genesis);
    for (height, action) in [
        (
            3,
            Action::ActivateProtocol {
                activation_height: 25,
            },
        ),
        (4, Action::RegisterAssetRule { rule: rule.clone() }),
        (
            5,
            Action::RegisterHolderPermit {
                permit: permit.clone(),
            },
        ),
        (
            10,
            Action::RevokeHolderPermit {
                permit_id: permit.permit_id,
                revoked_at_height: 10,
                reason_code: "issuer_request".into(),
            },
        ),
    ] {
        let votes = keys
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, k)| {
                let mut vote = FastLaneControlVoteV1 {
                    committee: committee.domain.clone(),
                    action_digest: action.digest().unwrap(),
                    validator_id: format!("validator-{i}"),
                    signature: vec![],
                };
                vote.signature = signature::sign(
                    ACTIVE,
                    &k.private_key,
                    FASTLANE_CONTROL_CONTEXT_V1,
                    &vote.signing_bytes().unwrap(),
                )
                .unwrap();
                vote
            })
            .collect();
        let certificate = FastLaneControlCertificateV1 {
            action: action.clone(),
            votes,
        };
        let previous = ledger.clone();
        let bare = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::Control {
                submission_fee: None,
                certificate: certificate.clone(),
            },
        };
        if height == 3 {
            let mut scheduled = ledger.clone();
            scheduled.scheduled_lane_control = Some(root_accounts::ScheduledLaneControl {
                governance_nonce: 1,
                effective_height: height,
                committee: committee.domain.clone(),
                action_digest: action.digest().unwrap(),
            });
            check_certificate_fee(&scheduled, &bare, height, rules, 0);
            continue;
        }
        assert!(!apply(&mut ledger, &bare, height, rules).accepted);
        assert_eq!(ledger, previous);
        let dual = height < 10;
        let instruction = FastLaneIssuerInstruction {
            committee: committee.domain.clone(),
            action,
            issuer: issuer.into(),
            public_key: if dual {
                day.public_key.clone()
            } else {
                root.public_key.clone()
            },
            authority: if dual {
                FastSwapOwnerAuthority::Dual { epoch: 1 }
            } else {
                FastSwapOwnerAuthority::Recovery { epoch: 1 }
            },
            inclusion_height: height,
        };
        let body = instruction.signing_bytes().unwrap();
        let ctx = FASTLANE_ISSUER_INSTRUCTION_CONTEXT;
        let everyday = dual.then(|| {
            signature::sign(
                EVERYDAY,
                &day.private_key,
                ctx,
                &deposit::signing_bytes(&body, 1, true, 0),
            )
            .unwrap()
        });
        let sig = signature::sign(
            ROOT,
            &root.private_key,
            ctx,
            &deposit::signing_bytes(&body, 1, dual, u8::from(dual)),
        )
        .unwrap();
        let signature = deposit::DepositWitness {
            epoch: 1,
            root_key: &root.public_key,
            everyday: everyday.as_deref(),
            root: &sig,
        }
        .encode_object();
        let signed = SignedFastLaneIssuerInstruction {
            instruction,
            algorithm_id: ROOT.algorithm_id().into(),
            signature,
        };
        if height == 4 {
            let bootstrap = |approvals| {
                let payload = FastSwapGovernanceBootstrapPayloadV1 {
                    committee: committee.clone(),
                    issuer_approvals: approvals,
                    asset_rules: vec![rule.clone()],
                    policies: Vec::new(),
                    activation_height: 8,
                };
                let authorities: Vec<_> = committee
                    .validators
                    .iter()
                    .map(|v| v.validator_id.clone())
                    .collect();
                let amendment = GovernanceAmendment {
                    amendment_id: "bootstrap".into(),
                    chain_id: chain.chain_id.clone(),
                    genesis_hash: bytes_to_hex(&chain.genesis_hash.0),
                    protocol_version: chain.protocol_version,
                    instance_id: "instance".into(),
                    proposal_id: "proposal".into(),
                    certificate_id: "certificate".into(),
                    proposer: authorities[0].clone(),
                    quorum: 5,
                    kind: format!(
                        "{}{}",
                        FASTSWAP_GOVERNANCE_BOOTSTRAP_KIND_PREFIX_V1,
                        bytes_to_hex(&payload.bootstrap_id().unwrap().0)
                    ),
                    value: FASTSWAP_SCHEMA_VERSION_V1,
                    activation_height: 0,
                    veto_until_height: 0,
                    paused: false,
                    support: authorities[..5].to_vec(),
                    votes: vec![],
                    signed_authorizations: vec![],
                    validators: authorities,
                };
                FastSwapGovernanceBootstrapV1 { amendment, payload }
            };
            let mut initial = ledger.clone();
            initial.fastswap_committees.clear();
            let previous = initial.clone();
            use postfiat_execution::fastswap_control::execute_fastswap_governance_bootstrap as apply_bootstrap;
            assert!(apply_bootstrap(&mut initial, &bootstrap(Vec::new()), height).is_err());
            assert_eq!(initial, previous);
            let valid = bootstrap(vec![signed.clone()]);
            let mut modified = valid.clone();
            modified.payload.issuer_approvals[0].signature[0] ^= 1;
            assert_eq!(
                modified.bootstrap_id().unwrap(),
                valid.bootstrap_id().unwrap()
            );
            assert!(apply_bootstrap(&mut initial, &modified, height).is_err());
            assert_eq!(initial, previous);
            apply_bootstrap(&mut initial, &valid, height).unwrap();
            assert!(initial.fast_lane_asset_rules.contains(&rule));
        }
        let tx = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::IssuerControl {
                submission_fee: None,
                certificate: certificate.clone(),
                approval: signed.clone(),
            },
        };
        assert!(!apply(&mut ledger, &tx, height + 1, rules).accepted);
        assert_eq!(ledger, previous);
        let mut altered = signed;
        altered.instruction.authority = FastSwapOwnerAuthority::Everyday { epoch: 1 };
        altered.instruction.public_key.clone_from(&day.public_key);
        altered.algorithm_id = EVERYDAY.algorithm_id().into();
        altered.signature = signature::sign(
            EVERYDAY,
            &day.private_key,
            &postfiat_types::root_accounts::everyday_lane_context(ctx, 1),
            &altered.instruction.signing_bytes().unwrap(),
        )
        .unwrap();
        let daily = FastLanePrimaryTransactionV1 {
            operation: FastLanePrimaryOperationV1::IssuerControl {
                submission_fee: None,
                certificate,
                approval: altered,
            },
        };
        if let Some(dir) = std::env::var_os("PFT_TEST_FASTLANE_FIXTURES") {
            let file = std::path::PathBuf::from(dir).join(format!("issuer-{height}.json"));
            let output = std::fs::File::create(file).unwrap();
            serde_json::to_writer(output, &(genesis, &previous, height, &tx, &daily, &bare))
                .unwrap();
        }
        assert!(!apply(&mut ledger, &daily, height, rules).accepted);
        assert_eq!(ledger, previous);
        if dual {
            let mut ordinary = ledger.clone();
            ordinary
                .account_mut(issuer)
                .unwrap()
                .root_authority
                .as_mut()
                .unwrap()
                .epochs[0]
                .guard = false;
            assert!(apply(&mut ordinary, &daily, height, rules).accepted);
        }
        check_certificate_fee(&ledger, &tx, height, rules, if dual { 129 } else { 128 });
        let receipt = apply(&mut ledger, &tx, height, rules);
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(ledger.account(issuer), previous.account(issuer));
    }
    assert!(ledger.fast_lane_asset_rules.contains(&rule));
    assert!(ledger.fast_lane_holder_permits.contains(&permit));
    assert_eq!(
        ledger.revoked_fast_lane_holder_permits[&bytes_to_hex(&permit.permit_id.0)],
        10
    );
    committee
}
