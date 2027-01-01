use super::*;

pub(super) fn signed<T: serde::de::DeserializeOwned>(
    key: &EverydayBackup,
    family: &str,
    unsigned: &impl serde::Serialize,
) -> T {
    let bytes = sign_everyday_transaction_for_hash(
        key,
        1,
        family,
        &serde_json::to_vec(unsigned).unwrap(),
        ChainHash::Sha3_384,
    )
    .unwrap_or_else(|message| panic!("{family} {message}"));
    serde_json::from_slice(&bytes).unwrap()
}

// Reuse the final NAV and market records. The two appointed owners replace
// the legacy holders of the issued balances and sign both legs anew.
fn swaps(store: &NodeStore, senders: &[Sender]) -> UnsignedAtomicSwapTransaction {
    let (a, b) = (&senders[0], &senders[1]);
    let mut u = super::super::atomic_swap_consensus::install_root_swap_fixture(
        store,
        [senders[2].0.clone(), senders[3].0.clone()],
    );
    let mut ledger = store.read_ledger().unwrap();
    let genesis = store.read_genesis().unwrap();
    let members = genesis
        .validator_profile
        .as_ref()
        .unwrap()
        .validators
        .iter()
        .map(|v| (v.binding.validator_id.clone(), v.binding.vote_key.clone()))
        .collect();
    ledger.fastpay_recovery_policy = Some(FastPayRecoveryPolicyV1 {
        schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
        activation_height: 2,
        max_validity_blocks: 5,
        max_recovery_blocks: 5,
        retired_schemes: Default::default(),
    });
    ledger.fastpay_recovery_committees.push(
        FastPayRecoveryCommitteeV1::from_public_keys_for_scheme(
            genesis.chain_id.clone(),
            genesis_hash(&genesis),
            genesis.protocol_version,
            1,
            2,
            100,
            members,
            validator_profile::ACTIVE,
        )
        .unwrap(),
    );
    ledger.trustlines.clear();
    u.signature_algorithm_id = EVERYDAY.algorithm_id().into();
    for (leg, owner, recipient) in [(&mut u.leg_0, &a.0, &b.0), (&mut u.leg_1, &b.0, &a.0)] {
        for account in [owner, recipient] {
            let mut line = TrustLine::new(
                account,
                &leg.issuer,
                &leg.asset_id,
                1_000_000,
                TRUSTLINE_STATE_EXPANSION_FEE,
            )
            .unwrap();
            line.authorized = true;
            if account == owner {
                line.balance = leg.amount;
            }
            ledger.trustlines.push(line);
        }
        leg.owner = owner.clone();
        leg.recipient = recipient.clone();
        leg.everyday_intent = Some(root_accounts::EverydayIntent {
            chain_hash: ChainHash::Sha3_384,
            epoch: 1,
        });
        leg.amount /= 5;
    }
    store.write_ledger(&ledger).unwrap();
    u
}

fn families() -> (tempfile::TempDir, Vec<Sender>, [MempoolState; 8]) {
    let ((tmp, seed), senders) = chain(69, None, 6, None);
    let dir = tmp.path();
    let store = NodeStore::new(dir);
    let genesis = store.read_genesis().unwrap();

    let to = &senders[1].0;
    let mut swap = swaps(&store, &senders);
    let hash = genesis_hash(&genesis);
    let mut lists: [MempoolState; 8] = std::array::from_fn(|_| MempoolState::empty());
    lists[0] = seed.clone();
    for sequence in 1..=4 {
        macro_rules! transaction {
            ($sender:ident,$kind:ident,$name:ident,$op:expr) => {
                $kind {
                    everyday_intent: None,
                    root_business: None,
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: hash.clone(),
                    protocol_version: genesis.protocol_version,
                    address_namespace: ADDRESS_NAMESPACE.into(),
                    transaction_kind: $name.into(),
                    signature_algorithm_id: EVERYDAY.algorithm_id().into(),
                    source: $sender.clone(),
                    fee: 10_000,
                    sequence,
                    operation: $op,
                }
            };
        }
        let (from, key, _) = &senders[4];
        let payment = signed(
            key,
            "payment",
            &UnsignedPaymentV2 {
                everyday_intent: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: hash.clone(),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.into(),
                transaction_kind: PAYMENT_V2_TRANSACTION_KIND.into(),
                signature_algorithm_id: EVERYDAY.algorithm_id().into(),
                from: from.clone(),
                to: to.clone(),
                amount: 10,
                fee: 1000,
                sequence,
                memos: vec![],
            },
        );
        lists[1].pending_payment_v2.push(MempoolPaymentV2Entry::new(
            postfiat_execution::payment_v2_tx_id(&payment),
            payment,
        ));
        let (from, key, _) = &senders[5];
        let asset = signed(
            key,
            "asset",
            &transaction!(
                from,
                UnsignedAssetTransaction,
                ASSET_CREATE_TRANSACTION_KIND,
                AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                    issuer: from.clone(),
                    code: format!("FILL{sequence}"),
                    version: 1,
                    precision: 2,
                    display_name: "Full blocks".into(),
                    max_supply: Some(1000),
                    requires_authorization: false,
                    freeze_enabled: false,
                    clawback_enabled: false,
                })
            ),
        );
        lists[2]
            .pending_asset_transactions
            .push(MempoolAssetTransactionEntry::new(
                postfiat_execution::asset_transaction_tx_id(&asset),
                asset,
            ));
        swap.leg_0.sequence = sequence;
        swap.leg_1.sequence = sequence;
        swap.swap_nonce = format!("{sequence:096x}");
        let (_, key, _) = &senders[0];
        let trade = SignedAtomicSwapTransaction {
            authorization_0: signed(key, "swap-leg-0", &swap),
            authorization_1: signed(&senders[1].1, "swap-leg-1", &swap),
            unsigned: swap.clone(),
        };
        lists[3]
            .pending_atomic_swaps
            .push(MempoolAtomicSwapEntry::new(
                postfiat_execution::atomic_swap_transaction_tx_id(&trade),
                trade,
            ));
        let (from, key, _) = &senders[4];
        let public = key.restore().unwrap().public_key.clone();
        let deposit: FastLanePrimaryTransactionV1 = signed(
            key,
            "owned-deposit",
            &OwnedDepositV1 {
                everyday_intent: None,
                domain: FastSwapChainDomainV1 {
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1(
                        hex_to_bytes(&hash).unwrap().try_into().unwrap(),
                    ),
                    protocol_version: genesis.protocol_version,
                },
                source_address: from.clone(),
                source_pubkey: public.clone(),
                sequence,
                fee_pft: 500,
                destination_owner_pubkey: public,
                asset: "PFT".into(),
                amount_atoms: 40,
                valid_through_height: 8,
                nonce: [sequence as u8; 32],
            },
        );
        if sequence == 1 {
            let receipt = crate::execution_actions::execute_fastlane_primary_for_chain(
                &genesis,
                &mut store.read_ledger().unwrap(),
                &deposit,
                4,
            );
            assert!(receipt.accepted, "{} {}", receipt.code, receipt.message);
        }
        lists[4]
            .pending_fastlane_primary
            .push(MempoolFastLanePrimaryEntry::new(
                postfiat_crypto_provider::bytes_to_hex(&deposit.tx_id().unwrap().0),
                deposit,
            ));
        let (from, key, _) = &senders[5];
        let escrow = signed(
            key,
            "escrow",
            &transaction!(
                from,
                UnsignedEscrowTransaction,
                ESCROW_CREATE_TRANSACTION_KIND,
                EscrowTransactionOperation::EscrowCreate(EscrowCreateOperation {
                    owner: from.clone(),
                    recipient: to.clone(),
                    asset_id: postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID.into(),
                    amount: 10,
                    condition: escrow_condition_hash(&format!("fill-{sequence}")).unwrap(),
                    finish_after: 0,
                    cancel_after: 1_000_000,
                })
            ),
        );
        lists[5]
            .pending_escrow_transactions
            .push(MempoolEscrowTransactionEntry::new(
                postfiat_execution::escrow_transaction_tx_id(&escrow),
                escrow,
            ));
        let (from, key, _) = &senders[4];
        let nft = signed(
            key,
            "nft",
            &transaction!(
                from,
                UnsignedNftTransaction,
                NFT_MINT_TRANSACTION_KIND,
                NftTransactionOperation::NftMint(NftMintOperation {
                    issuer: from.clone(),
                    collection_id: "NFT-003".into(),
                    serial: sequence,
                    owner: from.clone(),
                    metadata_hash: "ab".repeat(32),
                    metadata_uri: "ipfs://fill".into(),
                    flags: NFT_FLAG_TRANSFERABLE,
                    collection_flags: 0,
                    issuer_transfer_fee: 0,
                })
            ),
        );
        lists[6]
            .pending_nft_transactions
            .push(MempoolNftTransactionEntry::new(
                postfiat_execution::nft_transaction_tx_id(&nft),
                nft,
            ));
        let (from, key, _) = &senders[0];
        let offer = signed(
            key,
            "offer",
            &transaction!(
                from,
                UnsignedOfferTransaction,
                OFFER_CREATE_TRANSACTION_KIND,
                OfferTransactionOperation::OfferCreate(OfferCreateOperation {
                    owner: from.clone(),
                    taker_gets_asset_id: "PFT".into(),
                    taker_gets_amount: 60,
                    taker_pays_asset_id: swap.leg_0.asset_id.clone(),
                    taker_pays_amount: 30,
                    expiration_height: 100,
                })
            ),
        );
        lists[7]
            .pending_offer_transactions
            .push(MempoolOfferTransactionEntry::new(
                postfiat_execution::offer_transaction_tx_id(&offer),
                offer,
            ));
    }
    (tmp, senders, lists)
}

#[test]
fn every_kind_can_be_cut() {
    let (tmp, _, lists) = families();
    let dir = tmp.path();
    let seed = &lists[0];
    assert!(domain(dir).root_accounts);
    for (i, mut list) in lists.iter().cloned().enumerate() {
        let kind = [
            "transfer", "payment", "asset", "swap", "deposit", "escrow", "nft", "offer",
        ][i];
        eprintln!("testing {kind}");
        if i != 0 {
            let all = choose(dir, &list, 0, None).unwrap();
            assert_eq!(all.transaction_count(), 4, "{kind}");
            let avg = serde_json::to_vec(&all).unwrap().len() / 4;
            // Include the whole preceding non-transfer family. Each adjacent
            // pair has independent signers and shares the same byte limit.
            let previous = match i {
                2 => {
                    list.pending_payment_v2
                        .clone_from(&lists[1].pending_payment_v2);
                    4
                }
                3 => {
                    list.pending_asset_transactions
                        .clone_from(&lists[2].pending_asset_transactions);
                    4
                }
                4 => {
                    list.pending_atomic_swaps
                        .clone_from(&lists[3].pending_atomic_swaps);
                    4
                }
                5 => {
                    list.pending_fastlane_primary
                        .clone_from(&lists[4].pending_fastlane_primary);
                    4
                }
                6 => {
                    list.pending_escrow_transactions
                        .clone_from(&lists[5].pending_escrow_transactions);
                    4
                }
                7 => {
                    list.pending_nft_transactions
                        .clone_from(&lists[6].pending_nft_transactions);
                    4
                }
                _ => 0,
            };
            let combined = choose(dir, &list, 0, None).unwrap();
            assert_eq!(combined.transaction_count(), previous + 4);
            let prior_bytes = serde_json::to_vec(&combined).unwrap().len()
                - serde_json::to_vec(&all).unwrap().len();
            let size = serde_json::to_vec(&seed.pending[0].transfer).unwrap().len() + 1;
            list.pending = seed.pending[..(786_432 - avg - prior_bytes - 256) / size].to_vec();
        }
        let mut batch = choose(dir, &list, 0, None).unwrap();
        let n = batch.transaction_count();
        eprintln!(
            "{kind} selected {n} with {} transfers",
            batch.transactions.len()
        );
        if i != 0 {
            assert_eq!(batch.transactions.len(), list.pending.len());
        }
        execute(dir, &batch);
        // At the exact boundary, even one wrong member of an adjacent
        // family changes the passing count. Exercise both sides of the cut.
        if i != 0 {
            let bytes = serde_json::to_vec(&batch).unwrap().len();
            for (extra, expected) in [(0, n), (1, n - 1)] {
                PADDING.set(786_432 + extra - bytes);
                let at_limit = choose(dir, &list, 0, None).unwrap();
                assert_eq!(at_limit.transaction_count(), expected, "{kind}, +{extra}");
                if extra == 0 {
                    assert_eq!(at_limit, batch);
                }
            }
        }
        macro_rules! append {
            ($field:ident,$entries:ident,$tx:ident) => {{
                let used = batch.$field.len();
                assert_eq!(
                    n,
                    used + if i > 0 { list.pending.len() } else { 0 } + if i > 1 { 4 } else { 0 }
                );
                assert!((1..list.$entries.len()).contains(&used), "{kind} {used}");
                batch.$field.push(list.$entries[used].$tx.clone());
            }};
        }
        match i {
            0 => append!(transactions, pending, transfer),
            1 => append!(payments_v2, pending_payment_v2, payment),
            2 => append!(asset_transactions, pending_asset_transactions, transaction),
            3 => append!(atomic_swap_transactions, pending_atomic_swaps, transaction),
            4 => append!(
                fastlane_primary_transactions,
                pending_fastlane_primary,
                transaction
            ),
            5 => append!(
                escrow_transactions,
                pending_escrow_transactions,
                transaction
            ),
            6 => append!(nft_transactions, pending_nft_transactions, transaction),
            _ => append!(offer_transactions, pending_offer_transactions, transaction),
        }
        let error = postfiat_mempool_dag::check_account_budget_with_external_work(
            &domain(dir),
            &batch,
            |_| false,
            0,
        )
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "batch exceeds regular account byte budget"
        );
    }
}

use postfiat_rpc_sdk::root_accounts::{
    cosign_owned_deposit, deposit,
    objects::{self, Signer},
};
use postfiat_types::FastLanePrimaryOperationV1 as Lane;

fn dual<T: serde::de::DeserializeOwned>(
    family: &str,
    sender: &Sender,
    tx: &impl serde::Serialize,
) -> T {
    let approved = objects::sign(
        family,
        &serde_json::to_vec(tx).unwrap(),
        Signer::Approve(&sender.1, 1),
    )
    .unwrap();
    serde_json::from_slice(&objects::sign(family, &approved, Signer::Cosign(&sender.2)).unwrap())
        .unwrap()
}

fn signing_domain(store: &NodeStore) -> Domain {
    let genesis = store.read_genesis().unwrap();
    Domain {
        chain_hash: ChainHash::Sha3_384,
        genesis: hex_to_bytes(&genesis_hash(&genesis))
            .unwrap()
            .try_into()
            .unwrap(),
        chain_id: genesis.chain_id,
        protocol_version: genesis.protocol_version,
    }
}

fn guarded_list(kind: usize, second: bool) {
    let (tmp, senders, lists) = families();
    let dir = tmp.path();
    let store = NodeStore::new(dir);
    let mut ledger = store.read_ledger().unwrap();
    let mut list = MempoolState::empty();
    let index = match kind {
        3 => usize::from(second),
        4 | 6 => 4,
        5 => 5,
        _ => 0,
    };
    let owner = &senders[index];
    let auth = ledger
        .account_mut(&owner.0)
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap();
    auth.epochs.last_mut().unwrap().guard = true;
    auth.spending.limit = Some(0);
    store.write_ledger(&ledger).unwrap();
    macro_rules! object {
        ($family:literal, $field:ident, $entry:ident, $id:ident) => {{
            let mut tx = lists[kind].$field[0].transaction.unsigned.clone();
            tx.sequence = 2;
            let signed = dual($family, owner, &tx);
            list.$field
                .push($entry::new(postfiat_execution::$id(&signed), signed));
        }};
    }
    match kind {
        3 => {
            let mut swap = lists[3].pending_atomic_swaps[0]
                .transaction
                .unsigned
                .clone();
            let leg = if second {
                &mut swap.leg_1
            } else {
                &mut swap.leg_0
            };
            leg.everyday_intent = None;
            leg.root_authority = Some(SwapRootAuthority::Dual { epoch: 1 });
            leg.sequence = 2;
            leg.fee = 10000;
            let tx = SignedAtomicSwapTransaction {
                authorization_0: if second {
                    signed(&senders[0].1, "swap-leg-0", &swap)
                } else {
                    dual("swap-leg-0", owner, &swap)
                },
                authorization_1: if second {
                    dual("swap-leg-1", owner, &swap)
                } else {
                    signed(&senders[1].1, "swap-leg-1", &swap)
                },
                unsigned: swap,
            };
            list.pending_atomic_swaps.push(MempoolAtomicSwapEntry::new(
                postfiat_execution::atomic_swap_transaction_tx_id(&tx),
                tx,
            ));
        }
        4 => {
            let mut tx = lists[4].pending_fastlane_primary[0].transaction.clone();
            let Lane::OwnedDeposit { signed } = &mut tx.operation else {
                unreachable!()
            };
            cosign_owned_deposit(&owner.2, &signing_domain(&store), 1, signed).unwrap();
            list.pending_fastlane_primary
                .push(MempoolFastLanePrimaryEntry::new(
                    postfiat_crypto_provider::bytes_to_hex(&tx.tx_id().unwrap().0),
                    tx,
                ));
        }
        5 => object!(
            "escrow",
            pending_escrow_transactions,
            MempoolEscrowTransactionEntry,
            escrow_transaction_tx_id
        ),
        6 => object!(
            "nft",
            pending_nft_transactions,
            MempoolNftTransactionEntry,
            nft_transaction_tx_id
        ),
        7 => object!(
            "offer",
            pending_offer_transactions,
            MempoolOfferTransactionEntry,
            offer_transaction_tx_id
        ),
        _ => unreachable!(),
    }
    check_guarded_list(dir, list, &lists[0]);
}

fn check_guarded_list(dir: &Path, mut list: MempoolState, seed: &MempoolState) {
    let single = choose(dir, &list, 0, None).unwrap();
    execute(dir, &single);
    let bytes = serde_json::to_vec(&single).unwrap().len();
    let size = serde_json::to_vec(&seed.pending[0].transfer).unwrap().len() + 1;
    list.pending = seed.pending[..(786_432 - bytes) / size + 1].to_vec();
    let expected: TransactionBatch = old(dir, &list, "plain");
    assert_eq!(expected.transaction_count(), list.pending.len().div_ceil(2));
    assert_eq!(choose(dir, &list, 0, None).unwrap(), expected);
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn escrow_keeps_half() {
    guarded_list(5, false);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn nft_keeps_half() {
    guarded_list(6, false);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn offer_keeps_half() {
    guarded_list(7, false);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn first_swap_owner_keeps_half() {
    guarded_list(3, false);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn second_swap_owner_keeps_half() {
    guarded_list(3, true);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn guarded_owned_deposit_keeps_half() {
    guarded_list(4, false);
}

fn lane_domain(domain: &Domain) -> FastSwapChainDomainV1 {
    FastSwapChainDomainV1 {
        chain_id: domain.chain_id.clone(),
        genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
        protocol_version: domain.protocol_version,
    }
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn root_deposit_keeps_half() {
    let ((tmp, seed), senders) = chain(52, None, 1, None);
    let dir = tmp.path();
    let store = NodeStore::new(dir);
    let domain = signing_domain(&store);
    let owner = &senders[0];
    let public = owner.1.restore().unwrap().public_key;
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
    let mut ledger = store.read_ledger().unwrap();
    let validators: Vec<_> = store
        .read_genesis()
        .unwrap()
        .validator_profile
        .unwrap()
        .validators
        .into_iter()
        .map(|v| FastSwapValidatorV1 {
            validator_id: v.binding.validator_id,
            public_key: hex_to_bytes(&v.binding.vote_key).unwrap(),
        })
        .collect();
    let n = validators.len() as u16;
    let mut committee = FastSwapCommitteeV1 {
        domain: FastSwapCommitteeDomainV1 {
            chain: lane_domain(&domain),
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1::ZERO,
            validator_count: n,
            quorum: 2 * n / 3 + 1,
        },
        validators,
    };
    committee.domain.committee_root = committee.computed_root().unwrap();
    ledger.fastswap_committees.push(committee);
    ledger.fast_lane_asset_rules.push(rule.clone());
    store.write_ledger(&ledger).unwrap();
    let input = deposit::Input::Lane(FastLaneDepositV1 {
        everyday_intent: None,
        domain: lane_domain(&domain),
        source_address: owner.0.clone(),
        source_pubkey: public.clone(),
        sequence: 2,
        fee_pft: 10_000,
        destination_owner_pubkey: public,
        destination_holder_permit_id: None,
        asset_id: rule.asset_id,
        asset_rule_hash: rule.rule_hash().unwrap(),
        amount_atoms: 10,
        nonce: [3; 32],
    });
    let a = deposit::approve(&owner.1, 1, input).unwrap();
    let tx = deposit::sign(&owner.2, domain.chain_hash, 1, a.input, Some(&a.signature)).unwrap();
    let mut list = MempoolState::empty();
    list.pending_fastlane_primary
        .push(MempoolFastLanePrimaryEntry::new(
            postfiat_crypto_provider::bytes_to_hex(&tx.tx_id().unwrap().0),
            tx,
        ));
    let r = crate::execution_actions::execute_fastlane_primary_for_chain(
        &store.read_genesis().unwrap(),
        &mut store.read_ledger().unwrap(),
        &list.pending_fastlane_primary[0].transaction,
        4,
    );
    assert!(r.accepted, "{} {}", r.code, r.message);
    check_guarded_list(dir, list, &seed);
}

// The bridge and committee fixtures exercise the proposer at its byte check.
// They replace the last ordinary entry on the first attempt only. No remote
// receipt, committee vote or bridge state is needed to test this decision.
fn check_witness(
    dir: &Path,
    seed: &MempoolState,
    insert: impl FnOnce(&mut TransactionBatch) + 'static,
    root: bool,
) {
    let expected: TransactionBatch = old(dir, seed, "plain");
    assert_eq!(expected.transaction_count(), 27);
    WITNESS.set(Some(Box::new(insert)));
    let chosen = choose(dir, seed, 0, None).unwrap();
    if root {
        assert_eq!(chosen, expected);
    } else {
        assert_eq!(chosen.transaction_count(), 52);
    }
}

fn observer(grant: bool) {
    let ((tmp, list), senders) = chain(55, None, 2, None);
    let dir = tmp.path();
    let domain = signing_domain(&NodeStore::new(dir));
    let (owner, day, root) = &senders[0];
    let observation = VaultBridgeWithdrawalExecutionObservation {
        tx_exists: true,
        receipt_status: 1,
        source_chain_id: 1,
        vault_address: format!("0x{}", "12".repeat(20)),
        token_address: format!("0x{}", "13".repeat(20)),
        recipient: format!("0x{}", "14".repeat(20)),
        amount_atoms: 10,
        withdrawal_id: "ab".repeat(48),
        withdrawal_packet_hash: "aa".repeat(48),
        block_hash: "bc".repeat(32),
        tx_hash: "cd".repeat(32),
        log_index: 1,
        confirmation_depth: 3,
    };
    let hash = vault_bridge_withdrawal_execution_observation_root(&observation).unwrap();
    let mut op = VaultBridgeRedeemSettleOperation {
        issuer_or_redemption_account: senders[1].0.clone(),
        asset_id: "cd".repeat(48),
        redemption_id: observation.withdrawal_id.clone(),
        settlement_receipt_hash: hash.clone(),
        settled_atoms: 10,
        withdrawal_observations: vec![VaultBridgeWithdrawalExecutionAttestation {
            observer_scheme: None,
            account_grant: None,
            attestor: owner.clone(),
            observation_root: hash,
            signature_hex: String::new(),
            observation,
        }],
    };
    if grant {
        let approved = objects::sign_observation(
            &domain,
            &serde_json::to_vec(&op).unwrap(),
            owner,
            10,
            Signer::Approve(day, 1),
        )
        .unwrap();
        op = serde_json::from_slice(
            &objects::sign_observation(&domain, &approved, owner, 10, Signer::Cosign(root))
                .unwrap(),
        )
        .unwrap();
    } else {
        let scheme = root_accounts::SUCCESSOR.algorithm_id();
        let successor = EverydayBackup::generate_for(scheme).unwrap();
        let a = &mut op.withdrawal_observations[0];
        a.observer_scheme = Some(scheme.into());
        a.signature_hex = postfiat_crypto_provider::bytes_to_hex(
            &successor.sign(1, &a.observation.signing_bytes()).unwrap(),
        );
    }
    let tx = signed(
        &senders[1].1,
        "asset",
        &UnsignedAssetTransaction {
            everyday_intent: None,
            root_business: None,
            chain_id: domain.chain_id,
            genesis_hash: postfiat_crypto_provider::bytes_to_hex(&domain.genesis),
            protocol_version: domain.protocol_version,
            address_namespace: ADDRESS_NAMESPACE.into(),
            transaction_kind: VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND.into(),
            signature_algorithm_id: EVERYDAY.algorithm_id().into(),
            source: senders[1].0.clone(),
            fee: 10000,
            sequence: 1,
            operation: AssetTransactionOperation::VaultBridgeRedeemSettle(op),
        },
    );
    check_witness(dir, &list, move |b| b.asset_transactions.push(tx), grant);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn bridge_grant_keeps_half() {
    observer(true);
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn daily_bridge_observer_allows_search() {
    observer(false);
}

fn issuer(authority: FastSwapOwnerAuthority) {
    let ((tmp, list), senders) = chain(55, None, 1, None);
    let dir = tmp.path();
    let domain = signing_domain(&NodeStore::new(dir));
    let owner = &senders[0];
    let recovery = matches!(authority, FastSwapOwnerAuthority::Recovery { .. });
    let action = FastLaneControlActionV1::RevokeHolderPermit {
        permit_id: FastHolderPermitIdV1::ZERO,
        revoked_at_height: 4,
        reason_code: "test".into(),
    };
    let instruction = FastLaneIssuerInstruction {
        committee: FastSwapCommitteeDomainV1 {
            chain: lane_domain(&domain),
            fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_ML_DSA_87,
            committee_epoch: 1,
            committee_root: FastSwapCommitteeRootV1([1; 48]),
            validator_count: 4,
            quorum: 3,
        },
        action: action.clone(),
        issuer: owner.0.clone(),
        authority,
        inclusion_height: 4,
        public_key: if recovery {
            owner.2.public_key(&domain).unwrap()
        } else {
            owner.1.restore().unwrap().public_key
        },
    };
    let family = "fastlane-issuer-control";
    let approval = if recovery {
        serde_json::from_slice(
            &objects::sign(
                family,
                &serde_json::to_vec(&instruction).unwrap(),
                Signer::Recover(&owner.2, 1),
            )
            .unwrap(),
        )
        .unwrap()
    } else {
        dual(family, owner, &instruction)
    };
    let operation = Lane::IssuerControl {
        submission_fee: None,
        approval,
        certificate: FastLaneControlCertificateV1 {
            action,
            votes: vec![],
        },
    };
    check_witness(
        dir,
        &list,
        move |b| {
            b.fastlane_primary_transactions
                .push(FastLanePrimaryTransactionV1 { operation })
        },
        true,
    );
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn dual_issuer_keeps_half() {
    issuer(FastSwapOwnerAuthority::Dual { epoch: 1 });
}
#[test]
#[ignore = "requires the reference proposer test binaries"]
fn recovering_issuer_keeps_half() {
    issuer(FastSwapOwnerAuthority::Recovery { epoch: 1 });
}

#[test]
#[ignore = "requires the reference proposer test binaries"]
fn recovery_filings_keep_half() {
    let ((tmp, list), senders) = chain(55, None, 1, None);
    let dir = tmp.path();
    let domain = signing_domain(&NodeStore::new(dir));
    // The filing may settle earlier work. A daily signature here cannot
    // establish that all of that work is ordinary.
    let signed: SignedOwnedUnwrapOrderV3 = signed(
        &senders[0].1,
        "fastpay-unwrap",
        &OwnedUnwrapOrderV3 {
            domain: OwnedCertificateDomain {
                schema: OWNED_CERTIFICATE_DOMAIN_SCHEMA_V3.into(),
                chain_id: domain.chain_id,
                genesis_hash: postfiat_crypto_provider::bytes_to_hex(&domain.genesis),
                protocol_version: domain.protocol_version,
                registry_id: "ab".repeat(48),
            },
            recovery: FastPayOrderRecoveryV1 {
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                owner_key_epoch: Some(1),
                committee_epoch: 1,
                valid_from_height: 1,
                expires_at_height: 3,
                recovery_closes_at_height: 5,
                lock_id: String::new(),
            },
            inputs: vec![OwnedObjectRef {
                id: "aa".repeat(32),
                version: 1,
            }],
            to_address: senders[0].0.clone(),
            amount: 10,
            asset: "PFT".into(),
            fee: 1,
            nonce: 1,
            memos: vec![],
        },
    );
    let decision = Lane::FastPayRecoveryDecision {
        request: FastPayRecoveryDecisionRequestV1 {
            schema: FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
            submitted_at_height: 4,
            signed_order: FastPaySignedOrderV1::Unwrap(signed.clone()),
            cancel_attestations: vec![],
        },
    };
    let reveal = Lane::FastPayRecoveryReveal {
        certificate: FastPayCertificateV1::Unwrap(OwnedUnwrapCertificateV3 {
            order: signed.order,
            owner_pubkey_hex: signed.owner_pubkey_hex,
            owner_signature_hex: signed.owner_signature_hex,
            votes: vec![],
        }),
    };
    for operation in [decision, reveal] {
        check_witness(
            dir,
            &list,
            move |b| {
                b.fastlane_primary_transactions
                    .push(FastLanePrimaryTransactionV1 { operation })
            },
            true,
        );
    }
}
