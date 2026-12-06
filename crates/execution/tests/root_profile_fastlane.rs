#![cfg(feature = "new-devnet-accounts")]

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
        genesis_hash: FastSwapOpaqueHashV1([9; 48]),
        protocol_version: 1,
    };
    let committee = FastSwapCommitteeDomainV1 {
        chain: domain.clone(),
        fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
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
    for dual in [true, false] {
        let primary = if dual {
            day.public_key.clone()
        } else {
            root.public_key.clone()
        };
        let command = FastAssetControlCommandV1 {
            domain: committee.clone(),
            action: FastAssetControlActionV1::Freeze,
            input,
            issuer_address: address.clone(),
            issuer_control_pubkey: primary.clone(),
            expires_at_height: 25,
            nonce: [1; 32],
        };
        let bytes = command.canonical_bytes().unwrap();
        let mut freeze = SignedFastAssetControlCommandV1 {
            command,
            algorithm_id: ROOT.algorithm_id().into(),
            signature: proof(FASTLANE_ASSET_CONTROL_CONTEXT_V1, &bytes, dual),
        };
        let check = |tx: &SignedFastAssetControlCommandV1, h, certified| {
            postfiat_execution::fastswap_asset_control::validate_fast_asset_control_with_accounts(
                &lane,
                Some(&ledger),
                tx,
                h,
                certified,
            )
        };
        assert_eq!(check(&freeze, 8, false).is_ok(), dual);
        assert_eq!(check(&freeze, 9, false).is_ok(), !dual);
        if dual {
            assert!(check(&freeze, 8, true).is_ok());
            assert!(check(&freeze, 10, true).is_err());
        }
        freeze.command.nonce[0] ^= 1;
        assert!(check(&freeze, 8, false).is_err());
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
    let signed = |sequence, dual| {
        let body = FastLaneDepositV1 {
            domain: domain.clone(),
            source_address: address.clone(),
            source_pubkey: if dual {
                day.public_key.clone()
            } else {
                root.public_key.clone()
            },
            sequence,
            fee_pft: 500,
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
