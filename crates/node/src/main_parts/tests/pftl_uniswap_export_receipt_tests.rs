#[cfg(test)]
mod pftl_uniswap_export_receipt_tests {
    //! Two NAVCoin exports on a running local consensus v2 network, packed for
    //! the V1 and V2 export guests by the node's own exporter.
    //!
    //! The six validators of [`super::pftl_uniswap_export_rotation_tests`]
    //! certify every block on the real transport path. An issuer prices a coin
    //! and opens a V2 route. Two customers buy, then each exports what they
    //! bought. The second export shares its block with a rejected attempt at the
    //! same packet and with a pause of the route, and a new price follows, so
    //! neither export left the route as it is stored now.
    //!
    //! With `PFTL_EXPORT_V2_FIXTURE_DIR` set, the test also writes the first
    //! export's input (`receipt.json`), validator 0's data directory (`chain`)
    //! and the exports' names (`exports.json`) there, to run the node's commands
    //! on the same chain by hand.

    use super::pftl_uniswap_export_rotation_tests::{
        net_with, Net, CHAIN_ID, GOVERNANCE, TRANSPARENT,
    };
    use super::*;
    use postfiat_crypto_provider::{
        address_from_public_key, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign, MlDsa65KeyPair,
        ML_DSA_65_ALGORITHM,
    };
    use postfiat_node::{
        pftl_uniswap_export_proof_input, pftl_uniswap_receipt_witness,
        PftlUniswapExportProofInputOptions, PftlUniswapReceiptWitnessOptions,
        SignedFastSwapGovernanceBootstrapOptions,
    };
    use postfiat_pftl_uniswap_proofs::v2::{export_route_config_digest, ExportProofInput};
    use postfiat_types::*;
    use std::collections::BTreeMap;
    use std::io;

    const ROUTE: &str = "export-receipt-route";
    const UNIT: &str = "usd_1e6";
    const PRICE: u64 = 5_000_000;
    const NEXT_PRICE: u64 = 5_250_000;
    const ISSUE_BPS: u32 = 10_020;
    const REDEEM_BPS: u32 = 9_980;
    const CAPACITY: u64 = 100_000_000;
    const BASE_CONFIG: [u8; 48] = [0x5a; 48];
    const CONTROLLER: &str = "0x1111111111111111111111111111111111111111";
    const ADAPTER: &str = "0x2222222222222222222222222222222222222222";
    const WRAPPED: &str = "0x3333333333333333333333333333333333333333";
    /// Bytes of a V2 receipt's public values.
    const RECEIPT_VALUES: usize = 41 * 32;

    struct Wallet {
        key: MlDsa65KeyPair,
        address: String,
    }

    fn wallet(seed: u8) -> Wallet {
        let key = ml_dsa_65_keygen_from_seed(&[seed; 32]);
        let address = address_from_public_key(&key.public_key);
        Wallet { key, address }
    }

    fn reserve_packet(epoch: u64) -> String {
        format!("a{epoch}").repeat(48)
    }

    /// One customer's order and the export of all it bought.
    struct Order<'a> {
        customer: &'a Wallet,
        tag: &'static str,
        atoms: u64,
        recipient: &'static str,
    }

    impl Order<'_> {
        fn reservation_id(&self) -> String {
            format!("b{}", self.tag).repeat(48)
        }

        fn packet_hash(&self) -> String {
            format!("c{}", self.tag).repeat(48)
        }

        /// What the order costs: the price, rounded up, and the issue spread.
        fn settlement(&self) -> u64 {
            let base = postfiat_execution::required_vault_bridge_settlement_atoms(
                self.atoms, 6, PRICE, UNIT, UNIT, 6,
            )
            .expect("settlement value");
            (base * u64::from(ISSUE_BPS)).div_ceil(10_000)
        }
    }

    struct Market {
        issuer: Wallet,
        coin: String,
        dollar: String,
    }

    impl Market {
        fn create(&self, code: &str) -> AssetTransactionOperation {
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: self.issuer.address.clone(),
                code: code.to_string(),
                version: 1,
                precision: 6,
                display_name: format!("{code} on a local network"),
                max_supply: None,
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            })
        }

        fn register(&self, asset_id: &str, proof_profile: &str) -> AssetTransactionOperation {
            AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                issuer: self.issuer.address.clone(),
                asset_id: asset_id.to_string(),
                reserve_operator: self.issuer.address.clone(),
                proof_profile: proof_profile.to_string(),
                valuation_unit: UNIT.to_string(),
                redemption_account: self.issuer.address.clone(),
            })
        }

        /// A price reading and its finalization.
        fn price(
            &self,
            asset_id: &str,
            proof_profile: &str,
            epoch: u64,
            nav_per_unit: u64,
            circulating_supply: u64,
        ) -> [AssetTransactionOperation; 2] {
            let issuer = &self.issuer.address;
            [
                AssetTransactionOperation::NavReserveSubmit(NavReserveSubmitOperation {
                    source_provenance: Vec::new(),
                    issuer: issuer.clone(),
                    submitter: issuer.clone(),
                    asset_id: asset_id.to_string(),
                    epoch,
                    nav_per_unit,
                    circulating_supply,
                    verified_net_assets: 1_000_000_000_000,
                    proof_profile: proof_profile.to_string(),
                    source_root: "01".repeat(48),
                    attestor_root: "02".repeat(48),
                    reserve_packet_hash: reserve_packet(epoch),
                    reserve_accounts: Vec::new(),
                    sp1_proof_bytes: Vec::new(),
                    sp1_public_values: Vec::new(),
                }),
                AssetTransactionOperation::NavEpochFinalize(NavEpochFinalizeOperation {
                    issuer: issuer.clone(),
                    asset_id: asset_id.to_string(),
                    epoch,
                    reserve_packet_hash: reserve_packet(epoch),
                }),
            ]
        }

        fn policy(&self, policy_epoch: u64, nav_epoch: u64) -> PftlUniswapPrimaryMarketPolicyV2 {
            let mut policy = PftlUniswapPrimaryMarketPolicyV2 {
                spread_recipient: None,
                policy_hash: String::new(),
                policy_epoch,
                issue_multiplier_bps: ISSUE_BPS,
                redeem_multiplier_bps: REDEEM_BPS,
                issue_capacity_atoms: CAPACITY,
                redeem_capacity_atoms: CAPACITY,
                max_order_atoms: CAPACITY,
                min_order_atoms: 1,
                valid_from_height: 1,
                expires_at_height: 1_000,
                max_nav_age_blocks: 1_000,
                pricing_nav_epoch: nav_epoch,
                pricing_reserve_packet_hash: reserve_packet(nav_epoch),
            };
            policy.policy_hash = policy.computed_hash();
            policy
        }

        fn open_route(&self, committee: &FastSwapCommitteeV1) -> AssetTransactionOperation {
            AssetTransactionOperation::PftlUniswapRouteInitV2(PftlUniswapRouteInitV2Operation {
                operator: self.issuer.address.clone(),
                route_id: ROUTE.to_string(),
                route_config_digest: route_config_digest(),
                native_nav_asset_id: self.coin.clone(),
                settlement_asset_id: self.dollar.clone(),
                opening_inventory_atoms: 0,
                opening_inventory_holder: String::new(),
                handoff_controller: CONTROLLER.to_string(),
                settlement_adapter: ADAPTER.to_string(),
                wrapped_navcoin_token: WRAPPED.to_string(),
                ethereum_chain_id: 1,
                route_supply_cap_atoms: CAPACITY,
                packet_notional_cap_atoms: CAPACITY,
                latest_finalized_nav_epoch: 1,
                return_finality_blocks: 12,
                route_epoch: 1,
                outbound_verification_class: PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY
                    .to_string(),
                return_verification_class: PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT.to_string(),
                live_value_enabled: false,
                ethereum_verification_policy: EthereumRouteVerificationPolicyV1 {
                    authority_epoch: committee.domain.committee_epoch,
                    committee_root: committee.domain.committee_root,
                    minimum_confirmations: 12,
                    handoff_controller_code_hash: [0x71; 32],
                    wrapped_navcoin_code_hash: [0x72; 32],
                },
                primary_market_policy: self.policy(1, 1),
            })
        }

        /// The route's next epoch, at the coin's price of `nav_epoch`.
        fn advance_route(&self, route_epoch: u64, nav_epoch: u64) -> AssetTransactionOperation {
            AssetTransactionOperation::PftlUniswapRouteEpochAdvance(
                PftlUniswapRouteEpochAdvanceOperation {
                    settlement_source_asset_ids: None,
                    operator: self.issuer.address.clone(),
                    route_id: ROUTE.to_string(),
                    prior_route_epoch: route_epoch - 1,
                    next_route_epoch: route_epoch,
                    next_route_config_digest: route_config_digest(),
                    live_value_enabled: true,
                    next_primary_market_policy: self.policy(route_epoch, nav_epoch),
                },
            )
        }

        fn pause(&self, paused: bool) -> AssetTransactionOperation {
            AssetTransactionOperation::PftlUniswapRoutePause(PftlUniswapRoutePauseOperation {
                operator: self.issuer.address.clone(),
                route_id: ROUTE.to_string(),
                paused,
            })
        }

        /// The customer's paid order: the reservation and the subscription.
        fn buy(&self, order: &Order<'_>, expires_at_height: u64) -> [AssetTransactionOperation; 2] {
            let policy = self.policy(2, 1);
            [
                AssetTransactionOperation::PftlUniswapOrderReserve(
                    PftlUniswapOrderReserveOperation {
                        settlement_source_asset_id: None,
                        subscriber: order.customer.address.clone(),
                        route_id: ROUTE.to_string(),
                        reservation_id: order.reservation_id(),
                        ethereum_recipient: order.recipient.to_string(),
                        route_epoch: 2,
                        policy_epoch: policy.policy_epoch,
                        policy_hash: policy.policy_hash,
                        mint_amount_atoms: order.atoms,
                        max_settlement_value_atoms: order.settlement(),
                        expires_at_height,
                    },
                ),
                AssetTransactionOperation::PftlUniswapPrimarySubscribeV2(
                    PftlUniswapPrimarySubscribeV2Operation {
                        subscriber: order.customer.address.clone(),
                        route_id: ROUTE.to_string(),
                        reservation_id: order.reservation_id(),
                        subscription_nonce: order.reservation_id()[..64].to_string(),
                        settlement_asset_id: self.dollar.clone(),
                        settlement_value_atoms: order.settlement(),
                        pricing_nav_epoch: 1,
                        pricing_reserve_packet_hash: reserve_packet(1),
                    },
                ),
            ]
        }

        /// The export of everything the order bought, with the packet digest the
        /// chain derives.
        fn export(&self, order: &Order<'_>) -> AssetTransactionOperation {
            self.export_as(order, order.customer)
        }

        /// [`Self::export`] signed for by `owner`, whom the chain rejects unless
        /// it is the order's customer.
        fn export_as(&self, order: &Order<'_>, owner: &Wallet) -> AssetTransactionOperation {
            let nonce = order.packet_hash()[..64].to_string();
            let digest = PftlUniswapMintPacketV2 {
                route_config_digest: route_config_digest(),
                source_packet_hash: order.packet_hash(),
                reservation_id: order.reservation_id(),
                source_receipt_hash: "01".repeat(48),
                source_receipt_root: "02".repeat(48),
                settlement_asset_id: self.dollar.clone(),
                native_nav_asset_id: self.coin.clone(),
                pricing_reserve_packet_hash: reserve_packet(1),
                policy_hash_commitment: pftl_uniswap_keccak_commitment48(
                    "policy",
                    &self.policy(2, 1).policy_hash,
                )
                .expect("policy commitment"),
                route_epoch: 2,
                pricing_nav_epoch: 1,
                deadline_seconds: 1_800,
                nonce: nonce.clone(),
                destination_chain_id: 1,
                destination_controller: CONTROLLER.to_string(),
                wrapped_token: WRAPPED.to_string(),
                ethereum_recipient: order.recipient.to_string(),
                mint_amount_atoms: order.atoms,
                settlement_value_atoms: order.settlement(),
            }
            .evm_digest()
            .expect("packet digest");
            AssetTransactionOperation::PftlUniswapExportDebit(PftlUniswapExportDebitOperation {
                owner: owner.address.clone(),
                route_id: ROUTE.to_string(),
                packet_hash: order.packet_hash(),
                export_nonce: nonce,
                ethereum_recipient: order.recipient.to_string(),
                amount_atoms: order.atoms,
                reservation_id: Some(order.reservation_id()),
                settlement_value_atoms: Some(order.settlement()),
                destination_deadline_seconds: 1_800,
                refund_delay_blocks: 3,
                ethereum_packet_digest: Some(digest),
                ethereum_packet_schema_version: Some(PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V2),
            })
        }
    }

    fn route_config_digest() -> String {
        bytes_to_hex(&export_route_config_digest(
            &BASE_CONFIG,
            ISSUE_BPS,
            REDEEM_BPS,
        ))
    }

    /// The proof profile of both assets, and its registration.
    fn proof_profile(registrant: &str) -> (String, AssetTransactionOperation) {
        let profile = NavProofProfile::new(
            registrant.to_string(),
            NAV_PROFILE_VERIFIER_PLACEHOLDER.to_string(),
            "local-network".to_string(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            String::new(),
            String::new(),
            String::new(),
            0,
            0,
        )
        .expect("proof profile");
        let operation = NavProfileRegisterOperation {
            registrant: registrant.to_string(),
            verifier_kind: NAV_PROFILE_VERIFIER_PLACEHOLDER.to_string(),
            source_class: "local-network".to_string(),
            max_snapshot_age_blocks: 0,
            challenge_window_blocks: 0,
            max_epoch_gap_blocks: 0,
            settle_deadline_blocks: 0,
            min_challenge_bond: 0,
            min_attestations: 0,
            tolerance_bp: 0,
            bridge_observer_min_confirmations: 0,
            valuation_policy_hash: String::new(),
            vault_bridge_route_policy_hash: String::new(),
            sp1_program_vkey: String::new(),
            sp1_proof_encoding: String::new(),
            max_proof_bytes: 0,
            max_public_values_bytes: 0,
            public_values_schema: String::new(),
            source_manifest_hash: String::new(),
            valuation_unit_id: String::new(),
            max_observation_span_blocks: 0,
            allow_controlled_sources: false,
        };
        (
            profile.profile_id,
            AssetTransactionOperation::NavProfileRegister(operation),
        )
    }

    fn proposer(net: &Net) -> PathBuf {
        let leader = postfiat_ordering_fast::leader_for_view(&net.active(), net.height() + 1, 0)
            .expect("leader");
        net.dirs[Net::index(&leader)].clone()
    }

    fn fund(net: &mut Net, to: &Wallet) {
        let batch = net.root.join(format!("h{}-fund.json", net.height() + 1));
        create_transfer_batch(BatchTransferOptions {
            data_dir: proposer(net),
            key_file: Some(net.dirs[0].join("faucet_key.json")),
            to: to.address.clone(),
            amount: 100_000_000,
            batch_file: batch.clone(),
        })
        .expect("funding batch");
        net.round(TRANSPARENT, batch);
    }

    /// One certified round holding these signed operations, in this order. The
    /// chain accepts all of them.
    fn asset_round(net: &mut Net, operations: Vec<(&Wallet, AssetTransactionOperation)>) {
        let accepted = vec![true; operations.len()];
        assert_eq!(asset_round_with_rejections(net, operations), accepted);
    }

    /// [`asset_round`], returning which operations the chain accepted. A block
    /// keeps its rejected transactions.
    fn asset_round_with_rejections(
        net: &mut Net,
        operations: Vec<(&Wallet, AssetTransactionOperation)>,
    ) -> Vec<bool> {
        let height = net.height() + 1;
        let store = NodeStore::new(&net.dirs[0]);
        let genesis = store.read_genesis().expect("genesis");
        let ledger = store.read_ledger().expect("ledger");
        let genesis_hash = postfiat_execution::genesis_hash(&genesis);
        let mut sequences = BTreeMap::<String, u64>::new();
        let mut transactions = Vec::new();
        for (signer, operation) in operations {
            let sequence = sequences.entry(signer.address.clone()).or_insert_with(|| {
                ledger
                    .account(&signer.address)
                    .expect("funded signer")
                    .sequence
            });
            *sequence += 1;
            let unsigned = UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash.clone(),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: operation.transaction_kind().to_string(),
                signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                source: signer.address.clone(),
                fee: 200_000,
                sequence: *sequence,
                operation,
            };
            let signature = ml_dsa_65_sign(&signer.key.private_key, &unsigned.signing_bytes())
                .expect("signature");
            transactions.push(SignedAssetTransaction {
                unsigned,
                algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                public_key_hex: bytes_to_hex(&signer.key.public_key),
                signature_hex: bytes_to_hex(&signature),
            });
        }
        let domain = postfiat_mempool_dag::MempoolBatchDomain {
            root_accounts: false,
            account_verification_units: None,
            chain_id: genesis.chain_id,
            genesis_hash,
            protocol_version: genesis.protocol_version,
            fastpay_compact_filings: false,
        };
        let batch = postfiat_mempool_dag::build_mixed_transaction_batch_with_assets(
            &domain,
            Vec::new(),
            Vec::new(),
            transactions,
        )
        .expect("asset batch")
        .batch;
        let file = net.root.join(format!("h{height}-assets.json"));
        std::fs::write(&file, serde_json::to_vec(&batch).expect("json")).expect("write batch");
        net.round(TRANSPARENT, file);
        let receipts = store.read_receipts().expect("receipts");
        net.block(height)
            .receipt_ids
            .iter()
            .map(|id| {
                let receipt = receipts
                    .iter()
                    .find(|receipt| receipt.tx_id == *id)
                    .expect("block receipt");
                if !receipt.accepted {
                    eprintln!(
                        "rejected at {height} | {} {}",
                        receipt.code, receipt.message
                    );
                }
                receipt.accepted
            })
            .collect()
    }

    /// One certified round that puts the validators' bridge committee in force
    /// from the next block, made by the chain's governance commands.
    fn committee_round(net: &mut Net) -> FastSwapCommitteeV1 {
        let height = net.height() + 1;
        let data_dir = net.dirs[0].clone();
        let genesis = NodeStore::new(&data_dir).read_genesis().expect("genesis");
        let mut committee = FastSwapCommitteeV1 {
            domain: FastSwapCommitteeDomainV1 {
                chain: FastSwapChainDomainV1 {
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1(
                        hex_to_bytes(&postfiat_execution::genesis_hash(&genesis))
                            .expect("genesis hash")
                            .try_into()
                            .expect("48 bytes"),
                    ),
                    protocol_version: genesis.protocol_version,
                },
                fastswap_schema_version: FASTSWAP_SCHEMA_VERSION_V1,
                committee_epoch: 1,
                committee_root: FastSwapCommitteeRootV1::ZERO,
                validator_count: 6,
                quorum: 5,
            },
            validators: net
                .keys
                .iter()
                .map(|key| FastSwapValidatorV1 {
                    validator_id: key.node_id.clone(),
                    public_key: hex_to_bytes(&key.public_key_hex).expect("public key"),
                })
                .collect(),
        };
        committee.domain.committee_root = committee.computed_root().expect("committee root");
        let payload = FastSwapGovernanceBootstrapPayloadV1 {
            issuer_approvals: Vec::new(),
            committee: committee.clone(),
            asset_rules: Vec::new(),
            policies: Vec::new(),
            activation_height: height + 1,
        };
        let file = |name: &str| net.root.join(format!("h{height}-committee-{name}.json"));
        let validators = net.active();
        std::fs::write(file("payload"), serde_json::to_vec(&payload).expect("json"))
            .expect("write payload");
        create_fastswap_governance_bootstrap(FastSwapGovernanceBootstrapOptions {
            data_dir: data_dir.clone(),
            validators: validators.clone(),
            support: validators.clone(),
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            payload_file: file("payload"),
            amendment_file: file("amendment"),
            batch_file: file("unsigned"),
        })
        .expect("committee bootstrap");
        let authorization_files = validators
            .iter()
            .map(|validator| {
                sign_governance_amendment_authorization(GovernanceAuthorizationSignOptions {
                    data_dir: data_dir.clone(),
                    amendment_file: file("amendment"),
                    validator: validator.clone(),
                    validator_key_file: net.key_file(Net::index(validator)),
                    proposal_slot: height,
                    expires_at_height: height + 6,
                    authorization_file: file(validator),
                })
                .expect("committee authorization");
                file(validator)
            })
            .collect();
        assemble_signed_governance_amendment(GovernanceAmendmentAssembleOptions {
            data_dir: data_dir.clone(),
            amendment_file: file("amendment"),
            authorization_files,
            proposal_slot: height,
            output_file: file("signed"),
        })
        .expect("signed committee amendment");
        let batch = file("batch");
        assemble_signed_fastswap_governance_bootstrap(SignedFastSwapGovernanceBootstrapOptions {
            data_dir,
            payload_file: file("payload"),
            signed_amendment_file: file("signed"),
            proposal_slot: height,
            batch_file: batch.clone(),
        })
        .expect("signed committee bootstrap");
        net.round(GOVERNANCE, batch);
        committee
    }

    fn v1(net: &Net, order: &Order<'_>, prior_height: u64) -> io::Result<serde_json::Value> {
        pftl_uniswap_receipt_witness(PftlUniswapReceiptWitnessOptions {
            data_dir: net.dirs[0].clone(),
            route_id: None,
            packet_hash: order.packet_hash(),
            prior_checkpoint_block_id: net.block(prior_height).header.block_hash,
        })
        .map(|witness| serde_json::to_value(witness).expect("witness json"))
    }

    fn v2_from(
        data_dir: &Path,
        net: &Net,
        packet_hash: String,
        prior_height: u64,
        base: [u8; 48],
    ) -> io::Result<ExportProofInput> {
        pftl_uniswap_export_proof_input(PftlUniswapExportProofInputOptions {
            data_dir: data_dir.to_path_buf(),
            route_id: None,
            packet_hash,
            prior_checkpoint_block_id: net.block(prior_height).header.block_hash,
            base_route_config_digest: bytes_to_hex(&base),
        })
    }

    fn v2(net: &Net, order: &Order<'_>, prior_height: u64) -> io::Result<ExportProofInput> {
        v2_from(
            &net.dirs[0],
            net,
            order.packet_hash(),
            prior_height,
            BASE_CONFIG,
        )
    }

    fn json(input: &ExportProofInput) -> serde_json::Value {
        serde_json::to_value(input).expect("input json")
    }

    #[test]
    #[ignore = "a real-transport network; CI runs it alone (rust-ci.yml)"]
    fn queued_exports_verify_in_the_export_guests_after_the_route_moves_on() {
        // The placeholder profile prices the coin without a reserve proof, which
        // a new chain accepts only with this check off.
        let mut net = net_with(|genesis| genesis.nav_authentication_height = None);
        let issuer = wallet(0xd1);
        let coin = issued_asset_id(CHAIN_ID, &issuer.address, "LOCALNAV", 1).expect("coin id");
        let dollar = issued_asset_id(CHAIN_ID, &issuer.address, "LOCALUSD", 1).expect("dollar id");
        let market = Market {
            issuer,
            coin,
            dollar,
        };
        let (alice, bob) = (wallet(0xd2), wallet(0xd3));
        let first = Order {
            customer: &alice,
            tag: "1",
            atoms: 1_000_000,
            recipient: "0x4444444444444444444444444444444444444444",
        };
        let second = Order {
            customer: &bob,
            tag: "2",
            atoms: 2_500_000,
            recipient: "0x5555555555555555555555555555555555555555",
        };
        for account in [&market.issuer, &alice, &bob] {
            fund(&mut net, account);
        }
        let committee = committee_round(&mut net);

        // The coin, its settlement asset, their first prices, and the route.
        let issuer = &market.issuer;
        let (profile, register_profile) = proof_profile(&issuer.address);
        asset_round(
            &mut net,
            vec![
                (issuer, market.create("LOCALNAV")),
                (issuer, market.create("LOCALUSD")),
                (issuer, register_profile),
            ],
        );
        let mut operations = Vec::new();
        for customer in [&alice, &bob] {
            operations.push(AssetTransactionOperation::IssuedPayment(
                IssuedPaymentOperation {
                    from: issuer.address.clone(),
                    to: customer.address.clone(),
                    issuer: issuer.address.clone(),
                    asset_id: market.dollar.clone(),
                    amount: CAPACITY,
                },
            ));
        }
        operations.push(market.register(&market.coin, &profile));
        operations.push(market.register(&market.dollar, &profile));
        operations.extend(market.price(&market.coin, &profile, 1, PRICE, 0));
        operations.extend(market.price(&market.dollar, &profile, 1, 1_000_000, 2 * CAPACITY));
        asset_round(
            &mut net,
            operations.into_iter().map(|op| (issuer, op)).collect(),
        );
        asset_round(&mut net, vec![(issuer, market.open_route(&committee))]);
        asset_round(&mut net, vec![(issuer, market.advance_route(2, 1))]);

        // Both customers buy.
        let expires = net.height() + 100;
        let mut purchases = Vec::new();
        for order in [&first, &second] {
            for operation in market.buy(order, expires) {
                purchases.push((order.customer, operation));
            }
        }
        asset_round(&mut net, purchases);
        let bought = net.height();

        // A validator changes its key, and the new committee certifies the
        // first export.
        net.rotate_key(3, bought + 1);
        asset_round(&mut net, vec![(&alice, market.export(&first))]);
        let first_height = net.height();
        assert_eq!(first_height, bought + 2);
        let first_v1 = v1(&net, &first, bought + 1).expect("V1 witness while the route is current");
        let first_v2 = v2(&net, &first, bought).expect("V2 input across the key change");
        assert_eq!(first_v2.verify().expect("guest").len(), RECEIPT_VALUES);

        // The second export shares its block with a rejected attempt that names
        // the same packet, and with a pause. Then the price moves.
        let accepted = asset_round_with_rejections(
            &mut net,
            vec![
                (&alice, market.export_as(&second, &alice)),
                (&bob, market.export(&second)),
                (issuer, market.pause(true)),
            ],
        );
        assert_eq!(accepted, [false, true, true]);
        let second_height = net.height();
        let supply = first.atoms + second.atoms;
        let mut update = market
            .price(&market.coin, &profile, 2, NEXT_PRICE, supply)
            .to_vec();
        update.push(market.pause(false));
        update.push(market.advance_route(3, 2));
        asset_round(
            &mut net,
            update.into_iter().map(|op| (issuer, op)).collect(),
        );

        let ledger = NodeStore::new(&net.dirs[0]).read_ledger().expect("ledger");
        let stored =
            pftl_uniswap_route_state_hash(ledger.pftl_uniswap_route(ROUTE).expect("route"));
        for order in [&first, &second] {
            let receipt = ledger
                .pftl_uniswap_receipts
                .iter()
                .find(|receipt| receipt.packet_hash == Some(order.packet_hash()))
                .expect("export receipt");
            assert_ne!(receipt.state_after_hash, stored, "the route has moved on");
        }

        // The first export packs to the same bytes as before the route moved.
        assert_eq!(v1(&net, &first, bought + 1).expect("V1 witness"), first_v1);
        assert_eq!(
            json(&v2(&net, &first, bought).expect("V2 input")),
            json(&first_v2)
        );
        // The second never was the stored route: its block paused it too.
        let paused = v1(&net, &second, first_height).expect("V1 witness inside a block");
        assert_eq!(paused["route_state_after"]["paused"], false);
        assert_eq!(paused["block"]["header"]["height"], second_height);
        let second_v2 = v2(&net, &second, first_height).expect("V2 input inside a block");
        assert_eq!(second_v2.verify().expect("guest").len(), RECEIPT_VALUES);

        // The guest refuses an input that is not what the validators signed.
        let refusal = |edit: &dyn Fn(&mut serde_json::Value)| {
            let mut value = json(&second_v2);
            edit(&mut value);
            serde_json::from_value::<ExportProofInput>(value)
                .expect("altered input")
                .verify()
                .unwrap_err()
        };
        assert_eq!(
            refusal(&|value| value["target_payload_json"] =
                json(&first_v2)["target_payload_json"].clone()),
            "archive payload differs from signed block"
        );
        assert_eq!(
            refusal(&|value| value["witness"]["route_state_after"]["paused"] = true.into()),
            "export receipt does not bind the supplied route state"
        );
        assert_eq!(
            refusal(&|value| value["witness"]["receipt"]["amount_atoms"] = 9_000_000.into()),
            "receipt hash does not match its canonical fields"
        );
        assert_eq!(
            refusal(&|value| {
                value["witness"]["mint_packet"]["mint_amount_atoms"] = 9_000_000.into()
            }),
            "receipt is not the exact finalized export debit"
        );

        // The command names what it cannot do.
        let dir = &net.dirs[0];
        let refused = |result: io::Result<ExportProofInput>| result.unwrap_err().to_string();
        assert_eq!(
            refused(v2_from(
                dir,
                &net,
                second.packet_hash(),
                first_height,
                [0x5b; 48]
            )),
            "export multipliers disagree with route configuration"
        );
        assert_eq!(
            refused(v2_from(
                dir,
                &net,
                "c3".repeat(48),
                first_height,
                BASE_CONFIG
            )),
            "PFTL-Uniswap export packet is unavailable"
        );

        // An export that was minted or refunded needs no new proof.
        let settled = net.root.join("settled");
        copy_dir(dir, &settled);
        let store = NodeStore::new(&settled);
        let mut ledger = store.read_ledger().expect("ledger");
        ledger
            .pftl_uniswap_route_mut(ROUTE)
            .expect("route")
            .export_packets
            .get_mut(&first.packet_hash())
            .expect("packet")
            .status = PFTL_UNISWAP_EXPORT_STATUS_SOURCE_REFUNDED.to_string();
        store.write_ledger(&ledger).expect("write ledger");
        assert_eq!(
            refused(v2_from(
                &settled,
                &net,
                first.packet_hash(),
                bought,
                BASE_CONFIG
            )),
            "the export is already settled: source_refunded"
        );
        // Two routes can hold the same packet hash. Whichever comes first in the
        // ledger, and whichever is settled, the caller has to name one.
        for settled_first in [true, false] {
            let shared = net.root.join(format!("shared-{settled_first}"));
            copy_dir(dir, &shared);
            let store = NodeStore::new(&shared);
            let mut ledger = store.read_ledger().expect("ledger");
            let mut other = ledger.pftl_uniswap_route(ROUTE).expect("route").clone();
            other.route_id = "another-route".to_string();
            other
                .export_packets
                .get_mut(&first.packet_hash())
                .expect("packet")
                .status = PFTL_UNISWAP_EXPORT_STATUS_DESTINATION_CONSUMED.to_string();
            ledger.pftl_uniswap_routes.push(other);
            let listed = if settled_first {
                ledger.pftl_uniswap_routes.reverse();
                "another-route, export-receipt-route"
            } else {
                "export-receipt-route, another-route"
            };
            store.write_ledger(&ledger).expect("write ledger");
            let prior_v1 = net.block(bought + 1).header.block_hash;
            let prior_v2 = net.block(bought).header.block_hash;
            let packed = |route_id: Option<&str>| {
                let route_id = route_id.map(str::to_string);
                (
                    pftl_uniswap_receipt_witness(PftlUniswapReceiptWitnessOptions {
                        data_dir: shared.clone(),
                        route_id: route_id.clone(),
                        packet_hash: first.packet_hash(),
                        prior_checkpoint_block_id: prior_v1.clone(),
                    })
                    .map(|witness| serde_json::to_value(witness).expect("witness json"))
                    .map_err(|error| error.to_string()),
                    pftl_uniswap_export_proof_input(PftlUniswapExportProofInputOptions {
                        data_dir: shared.clone(),
                        route_id,
                        packet_hash: first.packet_hash(),
                        prior_checkpoint_block_id: prior_v2.clone(),
                        base_route_config_digest: bytes_to_hex(&BASE_CONFIG),
                    })
                    .map(|input| json(&input))
                    .map_err(|error| error.to_string()),
                )
            };
            let refused_as = |error: &str| (Err(error.to_string()), Err(error.to_string()));
            assert_eq!(
                packed(None),
                refused_as(&format!(
                    "more than one route holds this export packet, name one with --route-id: {listed}"
                ))
            );
            assert_eq!(
                packed(Some(ROUTE)),
                (Ok(first_v1.clone()), Ok(json(&first_v2)))
            );
            assert_eq!(
                packed(Some("another-route")),
                refused_as("the export is already settled: destination_consumed")
            );
            assert_eq!(
                packed(Some("no-such-route")),
                refused_as("PFTL-Uniswap export packet is unavailable")
            );
        }
        // A data directory without the early batches cannot replay.
        let pruned = net.root.join("pruned");
        copy_dir(dir, &pruned);
        let store = NodeStore::new(&pruned);
        let mut archive = store.read_batch_archive().expect("archive");
        archive.batches.remove(0);
        store.write_batch_archive(&archive).expect("write archive");
        let error = refused(v2_from(
            &pruned,
            &net,
            first.packet_hash(),
            bought,
            BASE_CONFIG,
        ));
        assert!(
            error.contains("keeps the batch archive from genesis"),
            "{error}"
        );

        eprintln!(
            "export receipts | {} blocks; exports at {first_height} and {second_height}",
            net.height()
        );
        if let Ok(dir) = std::env::var("PFTL_EXPORT_V2_FIXTURE_DIR") {
            let dir = PathBuf::from(dir);
            copy_dir(&net.dirs[0], &dir.join("chain"));
            // A V2 checkpoint cannot end on the key change's governance block,
            // and a V1 segment cannot cross it.
            let named = |order: &Order<'_>, prior_v1, prior_v2| {
                serde_json::json!({
                    "packet_hash": order.packet_hash(),
                    "prior_checkpoint_v1": net.block(prior_v1).header.block_hash,
                    "prior_checkpoint_v2": net.block(prior_v2).header.block_hash,
                    "amount_atoms": order.atoms,
                    "ethereum_recipient": order.recipient,
                })
            };
            let exports = serde_json::json!({
                "base_route_config": bytes_to_hex(&BASE_CONFIG),
                "exports": [
                    named(&first, bought + 1, bought),
                    named(&second, first_height, first_height),
                ],
            });
            for (name, value) in [("receipt.json", json(&first_v2)), ("exports.json", exports)] {
                std::fs::write(
                    dir.join(name),
                    serde_json::to_vec_pretty(&value).expect("fixture"),
                )
                .expect("write fixture");
            }
        }
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).expect("create directory");
        for entry in std::fs::read_dir(from).expect("read directory") {
            let entry = entry.expect("directory entry");
            let target = to.join(entry.file_name());
            if entry.file_type().expect("file type").is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).expect("copy file");
            }
        }
    }
}
