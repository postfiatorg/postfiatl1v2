// Activation tests for `navcoin_mint_backing_v1`: each rule keeps the
// historical result before the activation height (so archived blocks replay
// to the same state root) and takes the new result from it.
use super::*;

const HEIGHT: u64 = 11;
const HOLDER_SUPPLY: u64 = 2_000_000;
const MINT: u64 = 1_000_000;

fn base() -> AssetExecutionCompatibility {
    AssetExecutionCompatibility::strict().with_unverified_pftl_uniswap_bridge_fixture()
}

/// Unset, set but not reached, and reached.
fn cases() -> [(&'static str, AssetExecutionCompatibility, bool); 3] {
    [
        ("unset", base(), false),
        (
            "not yet active",
            base().with_navcoin_mint_backing_v1_activation_height(Some(HEIGHT + 1)),
            false,
        ),
        (
            "active",
            base().with_navcoin_mint_backing_v1_activation_height(Some(HEIGHT)),
            true,
        ),
    ]
}

fn submit(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    key: &MlDsa65KeyPair,
    kind: &str,
    operation: AssetTransactionOperation,
    compatibility: AssetExecutionCompatibility,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
) -> Receipt {
    let owner = address_from_public_key(&key.public_key);
    let tx = signed_asset_transaction_with_minimum_fee(
        genesis,
        ledger,
        key,
        kind,
        ledger.account(&owner).unwrap().sequence + 1,
        operation,
    );
    execute_asset_transaction_with_compatibility_and_orchard(
        genesis,
        ledger,
        &tx,
        HEIGHT,
        compatibility,
        orchard_balances,
    )
}

/// A NAV-tracked asset on a route that has not opted into the B23 facility.
/// The holder owns 2,000,000 atoms. `source_mode` also registers a source
/// series of the NAV-tracked settlement family.
struct Fixture {
    genesis: Genesis,
    ledger: LedgerState,
    issuer_key: MlDsa65KeyPair,
    issuer: String,
    holder: String,
    nav_asset_id: String,
    epoch: u64,
    packet_hash: String,
    source_series_id: Option<String>,
}

impl Fixture {
    fn issuer_submit(
        &mut self,
        kind: &str,
        operation: AssetTransactionOperation,
        compatibility: AssetExecutionCompatibility,
        orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    ) -> Receipt {
        submit(
            &self.genesis,
            &mut self.ledger,
            &self.issuer_key,
            kind,
            operation,
            compatibility,
            orchard_balances,
        )
    }
}

fn fixture(source_mode: bool) -> Fixture {
    let issuer_key = ml_dsa_65_keygen_from_seed(&[0x69; 32]);
    let issuer = address_from_public_key(&issuer_key.public_key);
    let (genesis, ledger, _, redeem) = facility_fixture_for_issuer(source_mode, &issuer);
    let nav_asset_id = ledger.pftl_uniswap_routes[0].native_nav_asset_id.clone();
    assert_eq!(
        issued_asset_supply(&ledger, &nav_asset_id).unwrap(),
        HOLDER_SUPPLY
    );
    Fixture {
        genesis,
        ledger,
        issuer_key,
        issuer,
        holder: redeem.owner,
        nav_asset_id,
        epoch: redeem.pricing_nav_epoch,
        packet_hash: redeem.pricing_reserve_packet_hash,
        source_series_id: redeem.settlement_source_asset_id,
    }
}

fn mint_operation(fixture: &Fixture, amount: u64) -> AssetTransactionOperation {
    AssetTransactionOperation::NavMintAtNav(NavMintAtNavOperation {
        issuer: fixture.issuer.clone(),
        to: fixture.holder.clone(),
        asset_id: fixture.nav_asset_id.clone(),
        amount,
        epoch: fixture.epoch,
        reserve_packet_hash: fixture.packet_hash.clone(),
        settlement_asset_id: String::new(),
        settlement_bucket_id: String::new(),
        settlement_allocation_id: String::new(),
        settlement_amount_atoms: 0,
    })
}

fn issuer_payment(fixture: &Fixture, asset_id: &str, amount: u64) -> AssetTransactionOperation {
    AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
        from: fixture.issuer.clone(),
        to: fixture.holder.clone(),
        issuer: fixture.issuer.clone(),
        asset_id: asset_id.to_string(),
        amount,
    })
}

fn shielded(asset_id: &str, live_total: u64) -> Vec<postfiat_types::AssetOrchardAssetBalance> {
    vec![postfiat_types::AssetOrchardAssetBalance {
        asset_id: asset_id.to_string(),
        ingress_total: live_total,
        egress_total: 0,
        live_total,
    }]
}

/// The finalized packet covers exactly the 2,000,000 atoms in issue, so
/// `nav_mint_at_nav` refuses one more atom. Before the height an issuer
/// `issued_payment` mints 1,000,000 past that cap. From the height it is
/// refused and the ledger is unchanged.
#[test]
fn issuer_payment_mint_of_nav_asset_follows_activation_height() {
    for (case, compatibility, active) in cases() {
        let mut fixture = fixture(false);
        assert_eq!(
            fixture.ledger.nav_assets[0].circulating_supply,
            HOLDER_SUPPLY
        );
        let receipt = {
            let operation = mint_operation(&fixture, 1);
            fixture.issuer_submit(
                NAV_MINT_AT_NAV_TRANSACTION_KIND,
                operation,
                compatibility,
                &[],
            )
        };
        assert_eq!(receipt.code, "nav_supply_cap_exceeded", "{case}");

        let before = fixture.ledger.clone();
        let receipt = {
            let operation = issuer_payment(&fixture, &fixture.nav_asset_id, MINT);
            fixture.issuer_submit(
                ISSUED_PAYMENT_TRANSACTION_KIND,
                operation,
                compatibility,
                &[],
            )
        };
        let supply = issued_asset_supply(&fixture.ledger, &fixture.nav_asset_id).unwrap();
        if active {
            assert_eq!(receipt.code, "nav_issuer_payment_disabled", "{case}");
            assert_eq!(supply, HOLDER_SUPPLY, "{case}");
            assert_eq!(
                fixture.ledger.trustlines, before.trustlines,
                "{case}: a refused payment must not move a balance"
            );
        } else {
            assert!(receipt.accepted, "{case}: {receipt:?}");
            assert_eq!(supply, HOLDER_SUPPLY + MINT, "{case}");
            assert!(
                supply > fixture.ledger.nav_assets[0].circulating_supply,
                "{case}: the historical rule lets supply pass the packet cap"
            );
        }
    }
}

/// The same rule for a source series of a NAV-tracked family: the series id
/// is not itself registered as a NAV asset.
#[test]
fn issuer_payment_mint_of_source_series_follows_activation_height() {
    for (case, compatibility, active) in cases() {
        let mut fixture = fixture(true);
        let series = fixture.source_series_id.clone().expect("source series");
        assert!(fixture.ledger.nav_asset(&series).is_none());
        let before = issued_asset_supply(&fixture.ledger, &series).unwrap();
        let receipt = {
            let operation = issuer_payment(&fixture, &series, MINT);
            fixture.issuer_submit(
                ISSUED_PAYMENT_TRANSACTION_KIND,
                operation,
                compatibility,
                &[],
            )
        };
        let after = issued_asset_supply(&fixture.ledger, &series).unwrap();
        if active {
            assert_eq!(receipt.code, "nav_issuer_payment_disabled", "{case}");
            assert_eq!(after, before, "{case}");
        } else {
            assert!(receipt.accepted, "{case}: {receipt:?}");
            assert_eq!(after, before + MINT, "{case}");
        }
    }
}

/// A payment between holders, a payment back to the issuer, and an issuer
/// payment of an asset that is not NAV-tracked are never refused by the rule.
#[test]
fn rule_leaves_other_issued_payments_alone() {
    for (case, compatibility, _) in cases() {
        let mut fixture = fixture(false);
        let to_issuer = AssetTransactionOperation::IssuedPayment(IssuedPaymentOperation {
            from: fixture.holder.clone(),
            to: fixture.issuer.clone(),
            issuer: fixture.issuer.clone(),
            asset_id: fixture.nav_asset_id.clone(),
            amount: 1,
        });
        let holder_key = ml_dsa_65_keygen_from_seed(&[0x63; 32]);
        let receipt = submit(
            &fixture.genesis,
            &mut fixture.ledger,
            &holder_key,
            ISSUED_PAYMENT_TRANSACTION_KIND,
            to_issuer,
            compatibility,
            &[],
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");

        let plain =
            AssetDefinition::new(&fixture.genesis.chain_id, &fixture.issuer, "PLN", 1, 6).unwrap();
        fixture.ledger.asset_definitions.push(plain.clone());
        fixture.ledger.trustlines.push(
            TrustLine::new(
                fixture.holder.clone(),
                fixture.issuer.clone(),
                plain.asset_id.clone(),
                100_000_000,
                0,
            )
            .unwrap(),
        );
        let receipt = {
            let operation = issuer_payment(&fixture, &plain.asset_id, MINT);
            fixture.issuer_submit(
                ISSUED_PAYMENT_TRANSACTION_KIND,
                operation,
                compatibility,
                &[],
            )
        };
        assert!(receipt.accepted, "{case}: {receipt:?}");
    }
}

/// The packet covers 3,000,000 atoms: 2,000,000 on trust lines and 1,000,000
/// shielded. Before the height the cap counts trust lines only, so the issuer
/// mints 1,000,000 that the packet does not cover. From the height that mint
/// is refused, and a mint the packet does cover is accepted.
#[test]
fn nav_mint_cap_counts_shielded_supply_from_activation_height() {
    const SHIELDED: u64 = 1_000_000;
    for (case, compatibility, active) in cases() {
        // Unbacked: every atom of the cap is already in issue.
        let mut fixture = fixture(false);
        fixture.ledger.nav_assets[0].circulating_supply = HOLDER_SUPPLY + SHIELDED;
        let orchard = shielded(&fixture.nav_asset_id, SHIELDED);
        let before = fixture.ledger.clone();
        let receipt = {
            let operation = mint_operation(&fixture, MINT);
            fixture.issuer_submit(
                NAV_MINT_AT_NAV_TRANSACTION_KIND,
                operation,
                compatibility,
                &orchard,
            )
        };
        let supply = issued_asset_supply(&fixture.ledger, &fixture.nav_asset_id).unwrap();
        if active {
            assert_eq!(receipt.code, "nav_shielded_supply_cap_exceeded", "{case}");
            assert_eq!(supply, HOLDER_SUPPLY, "{case}");
            assert_eq!(fixture.ledger.trustlines, before.trustlines, "{case}");
        } else {
            assert!(receipt.accepted, "{case}: {receipt:?}");
            assert_eq!(
                supply + SHIELDED,
                HOLDER_SUPPLY + SHIELDED + MINT,
                "{case}: total supply passes the packet cap by the minted amount"
            );
        }

        // Backed: the packet covers the shielded atoms and the new mint.
        let mut fixture = fixture_with_cap(HOLDER_SUPPLY + SHIELDED + MINT);
        let receipt = {
            let operation = mint_operation(&fixture, MINT);
            fixture.issuer_submit(
                NAV_MINT_AT_NAV_TRANSACTION_KIND,
                operation,
                compatibility,
                &orchard,
            )
        };
        assert!(receipt.accepted, "{case}: {receipt:?}");
        assert_eq!(
            issued_asset_supply(&fixture.ledger, &fixture.nav_asset_id).unwrap(),
            HOLDER_SUPPLY + MINT,
            "{case}"
        );
        // One atom more is past the cap under the new rule only.
        let receipt = {
            let operation = mint_operation(&fixture, 1);
            fixture.issuer_submit(
                NAV_MINT_AT_NAV_TRANSACTION_KIND,
                operation,
                compatibility,
                &orchard,
            )
        };
        assert_eq!(receipt.accepted, !active, "{case}: {receipt:?}");
    }
}

fn fixture_with_cap(cap: u64) -> Fixture {
    let mut fixture = fixture(false);
    fixture.ledger.nav_assets[0].circulating_supply = cap;
    fixture
}

/// With no shielded supply the new cap equals the historical one.
#[test]
fn nav_mint_cap_is_unchanged_without_shielded_supply() {
    for (case, compatibility, _) in cases() {
        let mut fixture = fixture_with_cap(HOLDER_SUPPLY + MINT);
        let other_asset = shielded(&"ab".repeat(48), 5_000_000);
        for (amount, code) in [(MINT, "accepted"), (1, "nav_supply_cap_exceeded")] {
            let receipt = {
                let operation = mint_operation(&fixture, amount);
                fixture.issuer_submit(
                    NAV_MINT_AT_NAV_TRANSACTION_KIND,
                    operation,
                    compatibility,
                    &other_asset,
                )
            };
            assert_eq!(receipt.code, code, "{case}: {receipt:?}");
        }
    }
}

/// `nav_redeem_at_nav` burns the holder's atoms. Before the height the cap
/// stays where it was, so the issuer mints the same number of atoms again in
/// the same epoch with nothing paid in, while the redemption is still owed.
/// From the height the cap follows the burn and that mint is refused.
#[test]
fn nav_redeem_at_nav_lowers_the_cap_from_activation_height() {
    const REDEEMED: u64 = 500_000;
    for (case, compatibility, active) in cases() {
        let mut fixture = fixture(false);
        let cap = fixture.ledger.nav_assets[0].circulating_supply;
        assert_eq!(cap, HOLDER_SUPPLY);
        let holder_key = ml_dsa_65_keygen_from_seed(&[0x63; 32]);
        let redeem = AssetTransactionOperation::NavRedeemAtNav(NavRedeemAtNavOperation {
            owner: fixture.holder.clone(),
            issuer: fixture.issuer.clone(),
            asset_id: fixture.nav_asset_id.clone(),
            amount: REDEEMED,
            epoch: fixture.epoch,
            reserve_packet_hash: fixture.packet_hash.clone(),
        });
        let receipt = submit(
            &fixture.genesis,
            &mut fixture.ledger,
            &holder_key,
            NAV_REDEEM_AT_NAV_TRANSACTION_KIND,
            redeem,
            compatibility,
            &[],
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");
        assert_eq!(
            issued_asset_supply(&fixture.ledger, &fixture.nav_asset_id).unwrap(),
            HOLDER_SUPPLY - REDEEMED,
            "{case}"
        );
        assert_eq!(fixture.ledger.nav_redemptions.len(), 1, "{case}");
        assert_eq!(
            fixture.ledger.nav_assets[0].circulating_supply,
            if active { cap - REDEEMED } else { cap },
            "{case}"
        );

        let operation = mint_operation(&fixture, REDEEMED);
        let receipt = fixture.issuer_submit(
            NAV_MINT_AT_NAV_TRANSACTION_KIND,
            operation,
            compatibility,
            &[],
        );
        let supply = issued_asset_supply(&fixture.ledger, &fixture.nav_asset_id).unwrap();
        if active {
            assert_eq!(receipt.code, "nav_supply_cap_exceeded", "{case}");
            assert_eq!(supply, HOLDER_SUPPLY - REDEEMED, "{case}");
        } else {
            assert!(receipt.accepted, "{case}: {receipt:?}");
            assert_eq!(
                supply, HOLDER_SUPPLY,
                "{case}: supply is back at the cap while the redemption is still owed"
            );
        }
    }
}

/// A cap already below the redeemed amount goes to zero. The exit is not
/// refused.
#[test]
fn nav_redeem_at_nav_is_never_refused_over_the_cap() {
    for (case, compatibility, active) in cases() {
        let mut fixture = fixture_with_cap(100);
        let holder_key = ml_dsa_65_keygen_from_seed(&[0x63; 32]);
        let redeem = AssetTransactionOperation::NavRedeemAtNav(NavRedeemAtNavOperation {
            owner: fixture.holder.clone(),
            issuer: fixture.issuer.clone(),
            asset_id: fixture.nav_asset_id.clone(),
            amount: 500_000,
            epoch: fixture.epoch,
            reserve_packet_hash: fixture.packet_hash.clone(),
        });
        let receipt = submit(
            &fixture.genesis,
            &mut fixture.ledger,
            &holder_key,
            NAV_REDEEM_AT_NAV_TRANSACTION_KIND,
            redeem,
            compatibility,
            &[],
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");
        assert_eq!(
            fixture.ledger.nav_assets[0].circulating_supply,
            if active { 0 } else { 100 },
            "{case}"
        );
    }
}

#[test]
fn funded_route_exits_at_zero_packet_cap_follow_activation() {
    for (case, compatibility, active) in cases() {
        let (genesis, mut ledger, key, redeem) = facility_fixture(false);
        ledger.nav_assets[0].circulating_supply = 100;
        let nav = &ledger.nav_assets[0];
        let direct_exit = AssetTransactionOperation::NavRedeemAtNav(NavRedeemAtNavOperation {
            owner: redeem.owner.clone(),
            issuer: nav.issuer.clone(),
            asset_id: nav.asset_id.clone(),
            amount: 100,
            epoch: nav.finalized_epoch,
            reserve_packet_hash: nav.finalized_reserve_packet_hash.clone(),
        });
        let receipt = submit(
            &genesis,
            &mut ledger,
            &key,
            NAV_REDEEM_AT_NAV_TRANSACTION_KIND,
            direct_exit,
            compatibility,
            &[],
        );
        assert!(receipt.accepted, "{case}: {receipt:?}");
        assert_eq!(
            ledger.nav_assets[0].circulating_supply,
            if active { 0 } else { 100 }
        );
        let mut private_ledger = ledger.clone();
        let private_redeem = AssetOrchardPrivatePrimaryRedeemActionPayload {
            version: 1,
            schema: "postfiat-asset-orchard-private-primary-redeem-action-v1".to_string(),
            pool_id: "asset-orchard-v1".to_string(),
            route_id: redeem.route_id.clone(),
            subscriber: redeem.owner.clone(),
            ethereum_recipient: redeem.owner.clone(),
            reservation_id: "c7".repeat(48),
            subscription_nonce: "c8".repeat(32),
            route_epoch: redeem.route_epoch,
            policy_epoch: redeem.policy_epoch,
            policy_hash: redeem.policy_hash.clone(),
            pricing_nav_epoch: 7,
            pricing_reserve_packet_hash: redeem.pricing_reserve_packet_hash.clone(),
            mint_amount_atoms: redeem.nav_amount_atoms,
            settlement_value_atoms: redeem.min_settlement_value_atoms,
            expires_at_height: 30,
            output_commitment: String::new(),
            encrypted_output: String::new(),
            output_validity_action_json: String::new(),
            proof_system_id: String::new(),
            circuit_id: String::new(),
            pool_domain: String::new(),
            anchor: String::new(),
            nullifier: String::new(),
            randomized_verification_key: String::new(),
            settlement_asset_tag_lo: 0,
            settlement_asset_tag_hi: 0,
            native_nav_asset_tag_lo: 0,
            native_nav_asset_tag_hi: 0,
            primary_binding_hash: String::new(),
            proof: String::new(),
            spend_authorization_signature: String::new(),
        };

        let receipt = submit(
            &genesis,
            &mut ledger,
            &key,
            PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND,
            AssetTransactionOperation::PftlUniswapPrimaryRedeem(redeem),
            compatibility,
            &[],
        );
        let private = apply_asset_orchard_private_primary_redeem_route_transition(
            &mut private_ledger,
            &private_redeem,
            HEIGHT,
            compatibility,
        );
        if active {
            assert!(receipt.accepted, "{case}: {receipt:?}");
            private.expect("funded private route exit");
            for result in [&ledger, &private_ledger] {
                let route = &result.pftl_uniswap_routes[0];
                assert_eq!(route.authorized_valid_supply_atoms, HOLDER_SUPPLY - MINT);
                assert_eq!(route.settlement_reserve_atoms, 7_000_000);
                assert_eq!(result.nav_assets[0].circulating_supply, 0);
            }
        } else {
            assert_eq!(receipt.code, "pftl_uniswap_nav_supply_underflow", "{case}");
            assert_eq!(private.unwrap_err().0, "pftl_uniswap_nav_supply_underflow");
        }
    }
}

#[test]
fn mint_max_supply_counts_orchard_from_activation() {
    for (case, compatibility, active) in cases() {
        let mut fixture = fixture_with_cap(HOLDER_SUPPLY + 2 * MINT);
        fixture
            .ledger
            .asset_definitions
            .iter_mut()
            .find(|asset| asset.asset_id == fixture.nav_asset_id)
            .unwrap()
            .max_supply = Some(HOLDER_SUPPLY + MINT);
        let orchard = shielded(&fixture.nav_asset_id, MINT);
        let op = mint_operation(&fixture, MINT);
        let receipt = fixture.issuer_submit(
            NAV_MINT_AT_NAV_TRANSACTION_KIND,
            op,
            compatibility,
            &orchard,
        );
        assert_eq!(
            receipt.code,
            if active {
                "issued_supply_cap_exceeded"
            } else {
                "accepted"
            },
            "{case}"
        );
    }
}

#[test]
fn family_packet_supply_includes_shielded_source_series_after_activation() {
    let fixture = fixture(true);
    let family = &fixture.ledger.nav_assets[1];
    let series = fixture.source_series_id.as_ref().unwrap();
    let bucket = &fixture.ledger.vault_bridge_bucket_states[0];
    let profile = NavProofProfile::new(
        fixture.issuer.clone(),
        NAV_PROFILE_VERIFIER_MULTI_FETCH,
        format!("vault_bridge:{}", bucket.source_domain),
        100,
        1,
        100,
        0,
        0,
        1,
        0,
        bucket.policy_hash.clone(),
        "",
        "",
        0,
        0,
    )
    .unwrap();
    let ledger_supply = issued_asset_family_supply(&fixture.ledger, &family.asset_id).unwrap();
    // Shield part of an existing source-series balance so economic supply stays constant.
    let mut ledger = fixture.ledger.clone();
    ledger
        .trustlines
        .iter_mut()
        .find(|line| line.asset_id == *series)
        .unwrap()
        .balance -= MINT;
    let orchard = shielded(series, MINT);
    let packet = NavReserveSubmitOperation {
        issuer: fixture.issuer.clone(),
        submitter: fixture.issuer.clone(),
        asset_id: family.asset_id.clone(),
        epoch: 1,
        nav_per_unit: VAULT_BRIDGE_UNIT,
        circulating_supply: ledger_supply,
        verified_net_assets: vault_bridge_counted_value_for_asset(
            &ledger.vault_bridge_bucket_states,
            &family.asset_id,
        )
        .unwrap(),
        proof_profile: profile.profile_id.clone(),
        source_root: vault_bridge_source_root_for_asset(
            &ledger.vault_bridge_bucket_states,
            &family.asset_id,
        )
        .unwrap(),
        attestor_root: String::new(),
        reserve_packet_hash: String::new(),
        reserve_accounts: vec![],
        sp1_proof_bytes: vec![],
        sp1_public_values: vec![],
    };
    for (case, compatibility, active) in cases() {
        let validation = validate_vault_bridge_reserve_packet_fields(
            &ledger,
            family,
            &profile,
            &packet,
            compatibility,
            HEIGHT,
            &orchard,
        );
        if active {
            validation.expect("shielding preserves the packet supply");
        } else {
            assert_eq!(
                validation.unwrap_err().0,
                "vault_bridge_circulating_supply_mismatch",
                "{case}"
            );
        }
    }
}
