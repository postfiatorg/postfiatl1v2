//! Ledger lifecycle tests inject decoded statements at the post-Groth16
//! boundary. The qualified proof and tamper test live in nav_sp1_verifier.
use super::*;
use crate::b23_facility_tests::{facility_fixture, signed_asset_transaction};
use postfiat_types::*;

const V: u64 = 1_000_000;
const GATE: u64 = 900;
fn rules() -> AssetExecutionCompatibility {
    AssetExecutionCompatibility::strict()
        .with_bridge_quorum_policy_v2_activation_height(Some(1))
        .with_bridge_cancel_v2_activation_height(Some(1))
        .with_navcoin_valuation_scale_v1_activation_height(Some(1))
        .with_navcoin_vault_safety_v1_activation_height(Some(1))
        .with_navcoin_overlay_guardrails_v1_activation_height(Some(GATE))
        .with_unverified_pftl_uniswap_bridge_fixture()
}

#[derive(Clone)]
struct Chain {
    g: Genesis,
    l: LedgerState,
    owner: String,
    id: String,
    rid: String,
    family: String,
}

impl Chain {
    fn setup() -> Self {
        Self::setup_with_allocation(None)
    }
    fn setup_with_allocation(retired: Option<u64>) -> Self {
        Self::setup_with_route(retired, None)
    }
    fn setup_with_route(retired: Option<u64>, route: Option<&VaultBridgeRouteProfileV1>) -> Self {
        let (g, mut l, _, redeem) = facility_fixture(true);
        let owner = redeem.owner;
        let id = l.nav_assets[0].asset_id.clone();
        let family = l.nav_assets[1].asset_id.clone();
        let rid = redeem.route_id;
        let mut profile = crate::unit_tests::reserve_profile();
        profile.max_snapshot_age_blocks = 150;
        profile.max_epoch_gap_blocks = 150;
        profile.challenge_window_blocks = 5;
        profile = profile
            .with_nav_reserve_bindings(
                NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1,
                "05".repeat(48),
                nav_reserve_valuation_unit_id("USDC").unwrap(),
                150,
                false,
            )
            .unwrap();
        l.nav_assets[0].proof_profile = profile.profile_id.clone();
        l.nav_assets[0].nav_per_unit = V;
        l.nav_assets[0].circulating_supply = 101_000 * V;
        l.nav_assets[0].finalized_epoch = 6;
        l.nav_assets[0].finalized_at_height = 890;
        l.nav_proof_profiles.push(profile);
        let (_, arc, mut op) = crate::tests::arc_real_proof_propose_fixture();
        let mut settlement = arc.nav_proof_profiles[0].clone();
        settlement.registered_by = l.nav_assets[1].issuer.clone();
        settlement.max_snapshot_age_blocks = 2000;
        if let Some(route) = route {
            op.policy_hash = route.profile_hash().unwrap();
            op.evidence.route_binding =
                vault_bridge_route_binding(&op.policy_hash, route.route_epoch).unwrap();
            settlement = settlement
                .with_vault_bridge_route_policy_hash(&op.policy_hash)
                .unwrap();
        }
        l.nav_assets[1].proof_profile = settlement.profile_id.clone();
        l.nav_proof_profiles.push(settlement);
        let total = 50_000 * V;
        let mut evidence = op.evidence;
        evidence.amount_atoms = total;
        evidence.deposit_id = vault_bridge_deposit_id(&evidence).unwrap();
        let root = vault_bridge_deposit_evidence_root(&evidence).unwrap();
        let mut deposit = VaultBridgeDepositRecord::new(
            &family,
            &root,
            evidence.clone(),
            &op.policy_hash,
            NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1,
            op.source_proof_hash,
            op.source_public_values_hash,
            op.proposer,
            880,
            2000,
        )
        .unwrap();
        deposit.finalized_at_height = 884;
        deposit.status = VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED.into();
        l.vault_bridge_deposits.push(deposit);
        let mut b =
            VaultBridgeBucketState::new(&family, evidence.source_domain(), &op.policy_hash, 885)
                .unwrap();
        b.gross_receipt_atoms = total;
        b.counted_value_atoms = total;
        b.outstanding_vault_bridge_atoms = total;
        let mut receipt = VaultBridgeReceipt::new(
            &g.chain_id,
            &family,
            evidence.source_domain(),
            evidence.source_asset_ref(),
            VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT,
            total,
            evidence.source_tx_or_attestation(),
            evidence.finality_ref(),
            evidence.vault_id(),
            &op.policy_hash,
            880,
            2000,
            Some(evidence),
        )
        .unwrap();
        receipt.finalized_at_height = 884;
        receipt.counted_at_height = 885;
        receipt.status = VAULT_BRIDGE_RECEIPT_STATUS_COUNTED.into();
        receipt.counted_value_atoms = total;
        receipt.allocated_value_atoms = total;
        receipt.bucket_id = b.bucket_id.clone();
        let a = VaultBridgeAllocation::new(
            &g.chain_id,
            &receipt.receipt_id,
            &family,
            &b.bucket_id,
            total,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_SUPPLY,
            format!("vault_bridge_deposit_claim:{root}"),
            885,
        )
        .unwrap();
        l.vault_bridge_allocations.push(a);
        l.vault_bridge_receipts.push(receipt);
        l.asset_definitions[2].source_bucket_id = b.bucket_id.clone();
        let second = "ca".repeat(48);
        let def = AssetDefinition::new_source_series(
            &l.asset_definitions[1],
            &second,
            &b.bucket_id,
            "second",
        )
        .unwrap();
        l.asset_definitions.push(def);
        l.vault_bridge_bucket_states[0] = b;
        let first = &mut l.pftl_uniswap_source_custody[0];
        first.enabled_for_issue = true;
        first.principal_atoms = 1000 * V;
        first.spread_atoms = 0;
        first.principal_by_height.insert(924, 1000 * V);
        first.last_principal_update_height = 924;
        l.pftl_uniswap_source_custody
            .push(PftlUniswapSourceCustody {
                route_id: rid.clone(),
                asset_id: second.clone(),
                principal_atoms: 0,
                spread_atoms: 0,
                enabled_for_issue: true,
                principal_by_height: Default::default(),
                last_principal_update_height: 0,
                reservation_escrows: Default::default(),
            });
        l.trustlines[0].balance = 101_000 * V;
        l.trustlines[0].limit = 200_000 * V;
        l.trustlines[1].balance = 0;
        l.trustlines[1].limit = total;
        let mut line = TrustLine::new(
            owner.clone(),
            l.nav_assets[1].issuer.clone(),
            second,
            total,
            0,
        )
        .unwrap();
        line.balance = 40_000 * V;
        l.trustlines.push(line);
        let route = &mut l.pftl_uniswap_routes[0];
        route.live_value_enabled = true;
        route.paused = false;
        route.route_supply_cap_atoms = 200_000 * V;
        route.packet_notional_cap_atoms = 10_000 * V;
        route.authorized_valid_supply_atoms = 101_000 * V;
        route.pftl_spendable_supply_atoms = 101_000 * V;
        route
            .native_spendable_balances_atoms
            .insert(owner.clone(), 101_000 * V);
        route.settlement_reserve_atoms = 1000 * V;
        let state = route.v2.as_mut().unwrap();
        state.non_nav_spread_atoms = 0;
        state.issue_capacity_used_atoms = 0;
        let p = &mut state.primary_market_policy;
        p.issue_multiplier_bps = 10_000;
        p.redeem_multiplier_bps = 10_000;
        p.issue_capacity_atoms = 20_000 * V;
        p.redeem_capacity_atoms = 20_000 * V;
        p.min_order_atoms = 10 * V;
        p.max_order_atoms = 10_000 * V;
        p.expires_at_height = 2000;
        p.max_nav_age_blocks = 150;
        p.policy_hash = p.computed_hash();
        route.validate().unwrap();
        append_pftl_uniswap_consensus_receipt(
            &mut l,
            PftlUniswapReceiptPlan {
                transition: "primary_subscription",
                route_id: &rid,
                state_before_hash: "aa".repeat(48),
                state_after_hash: "bb".repeat(48),
                packet_hash: Some("cc".repeat(48)),
                burn_event_hash: None,
                wallet: Some(owner.clone()),
                amount_atoms: Some(1000 * V),
                block_height: 924,
            },
        )
        .unwrap();
        let mut c = Self {
            g,
            l,
            owner,
            id,
            rid,
            family,
        };
        let v = c.values(6, 880, 885, 101_000);
        let nav = &c.l.nav_assets[0];
        let mut old = NavReservePacket::new(
            &c.id,
            &nav.issuer,
            &nav.issuer,
            6,
            V,
            101_000 * V,
            101_000 * V,
            &nav.proof_profile,
            &v.source_observation_root,
            &v.valuation_trust_root,
            &nav.finalized_reserve_packet_hash,
        )
        .unwrap();
        old.sp1_public_values = v.encode().unwrap();
        old.sp1_proof_bytes = vec![1];
        bind_packet(&mut old, v, 0);
        old.submitted_at_height = 886;
        old.state = NAV_RESERVE_STATE_FINALIZED.into();
        c.l.nav_reserve_packets.push(old);
        if let Some(t) = retired {
            c.allocation(t);
        }
        c.freeze(960);
        let base_assets = if retired.is_some_and(|t| t > 920) {
            99_900
        } else {
            100_000
        };
        c.submit(7, 920, 960, 964, base_assets, 101_000).unwrap();
        c.finish(969).unwrap();
        c
    }
    fn values(&self, epoch: u64, base: u64, h: u64, r: u64) -> NavReservePublicValuesV1 {
        let mut v = crate::unit_tests::reserve_values(&self.l.nav_proof_profiles[0]);
        v.nav_asset_id = self.id.clone();
        v.pftl_genesis_hash = genesis_hash(&self.g);
        v.observation_epoch = epoch;
        v.observation_not_before = base;
        v.observation_not_after = h;
        v.attested_value = 0;
        v.cryptographically_verified_value = r * V;
        v.verified_net_assets = r * V;
        v.total_liabilities = sum(self
            .l
            .nav_redemptions
            .iter()
            .filter(|r| r.state == NAV_REDEMPTION_STATE_PENDING)
            .map(|r| r.redemption_claim))
        .unwrap();
        v.gross_assets = r * V + v.total_liabilities;
        v
    }
    fn freeze(&mut self, h: u64) {
        checkpoint_nav_cutoff(&mut self.l, &[], h, &format!("{h:096x}"), GATE);
    }
    fn proposal(
        &self,
        v: &NavReservePublicValuesV1,
        sub: u64,
        supply: u64,
    ) -> Check<NavReserveSubmitOperation> {
        let proposal = nav_subscription_reserve_overlay_v2(&self.l, v, GATE, sub)?;
        let nav = &self.l.nav_assets[0];
        Ok(NavReserveSubmitOperation {
            source_provenance: Vec::new(),
            issuer: nav.issuer.clone(),
            submitter: nav.issuer.clone(),
            asset_id: self.id.clone(),
            epoch: v.observation_epoch,
            nav_per_unit: V,
            circulating_supply: supply * V,
            verified_net_assets: proposal.total_assets,
            proof_profile: nav.proof_profile.clone(),
            source_root: proposal.composite_source_root,
            attestor_root: v.valuation_trust_root.clone(),
            reserve_packet_hash: format!("{:096x}", v.observation_epoch),
            reserve_accounts: vec![],
            sp1_proof_bytes: vec![1],
            sp1_public_values: v.encode().unwrap(),
        })
    }
    fn submit(
        &mut self,
        epoch: u64,
        base: u64,
        h: u64,
        sub: u64,
        r: u64,
        supply: u64,
    ) -> Check<()> {
        let v = self.values(epoch, base, h, r);
        let op = self.proposal(&v, sub, supply)?;
        let (v, s) = bind_submission(
            &self.l,
            &self.g,
            &self.l.nav_assets[0],
            &self.l.nav_proof_profiles[0],
            &op,
            sub,
            GATE,
            v,
        )?;
        let mut p = NavReservePacket::new(
            &self.id,
            &op.issuer,
            &op.submitter,
            op.epoch,
            op.nav_per_unit,
            op.circulating_supply,
            op.verified_net_assets,
            &op.proof_profile,
            &op.source_root,
            &op.attestor_root,
            &op.reserve_packet_hash,
        )
        .unwrap();
        p.sp1_public_values = op.sp1_public_values;
        p.sp1_proof_bytes = op.sp1_proof_bytes;
        p.submitted_at_height = sub;
        p.cutoff_snapshot_id = Some(s.snapshot_id.clone());
        bind_packet(&mut p, v, s.overlay_value);
        p.validate().unwrap();
        self.l.nav_cutoff.insert(p.packet_id.clone(), s);
        self.l.nav_reserve_packets.push(p);
        Ok(())
    }
    fn tx(&mut self, op: Op, h: u64) -> Check<()> {
        self.tx_with_rules(op, h, rules())
    }
    fn tx_with_rules(
        &mut self,
        op: Op,
        h: u64,
        compatibility: AssetExecutionCompatibility,
    ) -> Check<()> {
        let key = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[0x63; 32]);
        let tx = signed_asset_transaction(&self.g, &key, op.transaction_kind(), 10, h, op.clone());
        let mut next = self.l.clone();
        let mut reserve_proof = None;
        apply_asset_operation(
            &self.g,
            &self.l,
            &mut next,
            &tx,
            h,
            compatibility,
            &[],
            &mut vec![],
            &mut reserve_proof,
        )?;
        if let Some(proof) = reserve_proof {
            proof.verify()?;
        }
        self.l = next;
        Ok(())
    }
    fn finish(&mut self, h: u64) -> Check<()> {
        let p = self.l.nav_reserve_packets.last().unwrap();
        self.tx(
            Op::NavEpochFinalize(NavEpochFinalizeOperation {
                issuer: p.issuer.clone(),
                asset_id: self.id.clone(),
                epoch: p.epoch,
                reserve_packet_hash: p.reserve_packet_hash.clone(),
            }),
            h,
        )
    }
    fn rotate(&mut self, h: u64) -> Check<()> {
        let state = self.l.pftl_uniswap_routes[0].v2.as_ref().unwrap();
        let mut p = state.primary_market_policy.clone();
        let nav = &self.l.nav_assets[0];
        p.policy_epoch += 1;
        p.pricing_nav_epoch = nav.finalized_epoch;
        p.pricing_reserve_packet_hash = nav.finalized_reserve_packet_hash.clone();
        p.policy_hash = p.computed_hash();
        self.tx(
            Op::PftlUniswapRouteEpochAdvance(PftlUniswapRouteEpochAdvanceOperation {
                operator: nav.issuer.clone(),
                route_id: self.rid.clone(),
                prior_route_epoch: state.route_epoch,
                next_route_epoch: state.route_epoch + 1,
                next_route_config_digest: format!("{h:096x}"),
                live_value_enabled: true,
                next_primary_market_policy: p,
                settlement_source_asset_ids: None,
            }),
            h,
        )
    }
    fn issue(&mut self, h: u64, n: u64) -> Check<()> {
        self.issue_order(h, h, n)
    }
    fn issue_order(&mut self, h: u64, order: u64, n: u64) -> Check<()> {
        let state = self.l.pftl_uniswap_routes[0].v2.as_ref().unwrap();
        let p = state.primary_market_policy.clone();
        let reservation_id = format!("{order:096x}");
        let reserve = PftlUniswapOrderReserveOperation {
            settlement_source_asset_id: Some(
                self.l.pftl_uniswap_source_custody[1].asset_id.clone(),
            ),
            subscriber: self.owner.clone(),
            route_id: self.rid.clone(),
            reservation_id: reservation_id.clone(),
            ethereum_recipient: format!("0x{:040x}", h),
            route_epoch: state.route_epoch,
            policy_epoch: p.policy_epoch,
            policy_hash: p.policy_hash,
            mint_amount_atoms: n * V,
            max_settlement_value_atoms: n * V,
            expires_at_height: h + 50,
        };
        self.tx(
            Op::PftlUniswapOrderReserve(reserve),
            if order == h { h - 1 } else { h },
        )?;
        self.tx(
            Op::PftlUniswapPrimarySubscribeV2(PftlUniswapPrimarySubscribeV2Operation {
                subscriber: self.owner.clone(),
                route_id: self.rid.clone(),
                reservation_id,
                subscription_nonce: format!("{order:064x}"),
                settlement_asset_id: self.family.clone(),
                settlement_value_atoms: n * V,
                pricing_nav_epoch: p.pricing_nav_epoch,
                pricing_reserve_packet_hash: p.pricing_reserve_packet_hash,
            }),
            h,
        )
    }
    fn release(&mut self, h: u64, order: u64) {
        self.tx(
            Op::PftlUniswapOrderRelease(PftlUniswapOrderReleaseOperation {
                releaser: self.owner.clone(),
                route_id: self.rid.clone(),
                reservation_id: format!("{order:096x}"),
            }),
            h,
        )
        .unwrap();
    }
    fn redeem(&mut self, h: u64, n: u64, index: usize) -> Check<()> {
        let state = self.l.pftl_uniswap_routes[0].v2.as_ref().unwrap();
        let p = &state.primary_market_policy;
        self.tx(
            Op::PftlUniswapPrimaryRedeem(PftlUniswapPrimaryRedeemOperation {
                settlement_source_asset_id: Some(
                    self.l.pftl_uniswap_source_custody[index].asset_id.clone(),
                ),
                owner: self.owner.clone(),
                settlement_recipient: self.owner.clone(),
                route_id: self.rid.clone(),
                redemption_nonce: format!("{h:064x}"),
                nav_amount_atoms: n * V,
                min_settlement_value_atoms: n * V,
                route_epoch: state.route_epoch,
                policy_epoch: p.policy_epoch,
                policy_hash: p.policy_hash.clone(),
                pricing_nav_epoch: p.pricing_nav_epoch,
                pricing_reserve_packet_hash: p.pricing_reserve_packet_hash.clone(),
                expires_at_height: h + 10,
            }),
            h,
        )
    }
    fn flow(&self) -> Counters {
        let f = self.l.nav_flow.get(&self.id).unwrap();
        let p = self.l.nav_reserve_packets.last().unwrap();
        combine(
            f.counters,
            self.l.nav_cutoff.get(&p.packet_id).unwrap().counter_origins,
            true,
        )
        .unwrap()
    }
    fn epoch8() -> Self {
        let mut c = Self::setup();
        c.freeze(1000);
        c.submit(8, 920, 1000, 1005, 100_000, 101_000).unwrap();
        c.finish(1010).unwrap();
        c.rotate(1010).unwrap();
        c
    }
    fn traded() -> Self {
        let mut c = Self::epoch8();
        let pin = c.l.nav_cutoff.clone();
        c.issue(1012, 2000).unwrap();
        c.issue(1015, 3000).unwrap();
        c.release(1016, 1012);
        c.release(1016, 1015);
        c.redeem(1018, 1000, 1).unwrap();
        c.redeem(1025, 1000, 0).unwrap();
        assert_eq!(pin, c.l.nav_cutoff);
        c
    }
}

#[test]
fn vault_bridge_proof_lock_resolves_rotated_backing_in_the_parent_projection() {
    use crate::tests::vault_bridge_proof_lock::{amendment, govern};

    let mut route: VaultBridgeRouteProfileV1 = serde_json::from_slice(include_bytes!(
        "../../../docs/evidence/arc-mvp-20260828/route-profile.corrected.json"
    ))
    .unwrap();
    route.asset_id = facility_fixture(true).1.nav_assets[1].asset_id.clone();
    route.max_snapshot_age_blocks = 2000;
    let mut c = Chain::setup_with_route(None, Some(&route));
    let mut gov = GovernanceState::new(1);
    gov.amendments.push(amendment(
        GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT,
        1,
    ));
    gov.amendments.push(amendment(
        GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT,
        1000,
    ));
    govern(&mut gov, route);
    let original = c.l.nav_proof_profiles.last().unwrap().clone();
    let next = original
        .clone()
        .with_vault_bridge_route_policy_hash("de".repeat(48))
        .unwrap();
    c.l.nav_assets[1].proof_profile = next.profile_id.clone();
    c.l.nav_proof_profiles.push(next);
    let root = "42".repeat(48);
    let expected = project_nav_parent(&c.l, &[], 1000, &root, GATE);
    assert!(expected.assets[&c.id].bucket_errors.is_empty());
    let mut sibling = original.clone();
    sibling.sp1_program_vkey = format!("0x{}", "72".repeat(32));
    c.l.nav_proof_profiles.push(
        sibling
            .with_vault_bridge_route_policy_hash(&original.vault_bridge_route_policy_hash)
            .unwrap(),
    );
    let project = |h| project_nav_parent_with_governance(&c.l, &[], h, &root, GATE, Some(&gov));
    assert_eq!(project(999).assets[&c.id].bucket_errors.len(), 1);
    assert_eq!(project(1000), expected);
}

#[test]
fn n14_multi_issuance() {
    let c = Chain::traded();
    assert_eq!(c.flow().flow_in, 5_000_000_000);
    assert_eq!(c.flow().flow_out, 2_000_000_000);
    assert_eq!(c.l.nav_assets[0].circulating_supply, 104_000 * V);
    assert_eq!(c.l.pftl_uniswap_source_custody[0].principal_atoms, 0);
    assert_eq!(
        c.l.pftl_uniswap_source_custody[1].principal_by_height,
        BTreeMap::from([(1012, 2000 * V), (1015, 2000 * V)])
    );
}

#[test]
fn n07_strict_conversion() {
    for (unit, want) in [
        ("micro_usd", Ok(300)),
        ("unknown", Err(UNIT)),
        ("usd_1e39", Err(UNIT)),
    ] {
        assert_eq!(
            vault_bridge_atoms_to_nav_value_with_mode(3, "usd_1e8", unit, 8, true).map_err(|e| e.0),
            want
        )
    }
}

impl Chain {
    fn allocation(&mut self, retired: u64) -> VaultBridgeAllocation {
        let b = &mut self.l.vault_bridge_bucket_states[0];
        b.outstanding_vault_bridge_atoms -= 100 * V;
        b.nav_subscription_allocations_atoms += 100 * V;
        let mut a = VaultBridgeAllocation::new(
            &self.g.chain_id,
            &self.l.vault_bridge_receipts[0].receipt_id,
            &self.family,
            &b.bucket_id,
            100 * V,
            VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION,
            nav_subscription_recipient_consumer_id(&self.id, &self.owner),
            886,
        )
        .unwrap();
        a.retired_at_height = retired;
        self.l.vault_bridge_allocations.push(a.clone());
        a
    }
    fn refresh(&mut self, cutoff: u64, total: u64) {
        self.freeze(cutoff);
        self.submit(9, cutoff, cutoff, cutoff + 3, total, total)
            .unwrap();
        self.finish(cutoff + 8).unwrap();
        self.rotate(cutoff + 8).unwrap();
    }
}
#[test]
fn n08_allocation_only_watermark_expiry_and_evidence() {
    let mut c = Chain::setup();
    c.l.pftl_uniswap_source_custody.clear();
    c.l.pftl_uniswap_routes.clear();
    c.l.nav_flow.clear();
    c.allocation(890);
    let read = |l: &LedgerState| {
        select(project(l, &l.nav_assets[0], 1000, 880, &[])?, 890, 1000)
            .map(|v| v.allocations.len())
    };
    assert_eq!(read(&c.l), Ok(0));
    for (t, result) in [
        (899, Err("nav_overlay_expired")),
        (900, Ok(1)),
        (1001, Err(HEIGHT)),
    ] {
        c.l.vault_bridge_allocations[1].retired_at_height = t;
        assert_eq!(read(&c.l).map_err(|e| e.0), result);
    }
    c.l.vault_bridge_allocations[1].retired_at_height = 900;
    c.l.vault_bridge_receipts[0].bridge_deposit_evidence = None;
    assert_eq!(read(&c.l).unwrap_err().0, BACKING);
}
#[test]
fn n09_fold_before_debit() {
    let mut c = Chain::setup();
    let s = &mut c.l.pftl_uniswap_source_custody[0];
    s.principal_atoms = 100;
    s.principal_by_height = [(900, 80), (980, 20)].into();
    s.last_principal_update_height = 980;
    let frozen = s.clone();
    date_principal(s, 1001, 7, false).unwrap();
    s.principal_atoms -= 7;
    assert_eq!(s.principal_by_height, BTreeMap::from([(980, 13)]));
    assert_eq!(s.validate_principal(900, 1001), Ok(80));
    assert_eq!(
        frozen
            .principal_by_height
            .range(931..)
            .map(|(_, n)| n)
            .sum::<u64>(),
        20
    );
    date_principal(s, 1001, 7, true).unwrap();
    s.principal_atoms += 7;
    date_principal(s, 1001, 10, true).unwrap();
    s.principal_atoms += 10;
    assert_eq!(s.principal_by_height[&1001], 17);
    date_principal(s, 1002, 110, false).unwrap();
    s.principal_atoms = 0;
    assert_eq!(s.last_principal_update_height, 1002);
    assert!(s.principal_by_height.is_empty());
}

#[test]
fn n10_shared_bucket_order_and_orchard_capacity() {
    let mut c = Chain::setup();
    c.l.trustlines[2].balance = 0;
    c.l.vault_bridge_bucket_states[0].outstanding_vault_bridge_atoms = 100;
    let mut r = c.l.pftl_uniswap_routes[0].clone();
    r.route_id = "second".into();
    c.l.pftl_uniswap_routes.push(r);
    let mut s = c.l.pftl_uniswap_source_custody[0].clone();
    s.route_id = "second".into();
    s.principal_atoms = 41;
    s.principal_by_height.insert(924, 41);
    c.l.pftl_uniswap_source_custody[0].principal_atoms = 60;
    c.l.pftl_uniswap_source_custody[0]
        .principal_by_height
        .insert(924, 60);
    c.l.pftl_uniswap_source_custody[1] = s;
    append_pftl_uniswap_consensus_receipt(
        &mut c.l,
        PftlUniswapReceiptPlan {
            transition: "redemption_funded",
            route_id: "second",
            state_before_hash: "11".repeat(48),
            state_after_hash: "22".repeat(48),
            packet_hash: None,
            burn_event_hash: None,
            wallet: Some(c.owner.clone()),
            amount_atoms: Some(41),
            block_height: 924,
        },
    )
    .unwrap();
    let read = |l: &LedgerState, balances: &[AssetOrchardAssetBalance]| -> Check<String> {
        let view = select(
            project(l, &l.nav_assets[0], 1000, GATE, balances)?,
            920,
            1000,
        )?;
        assert_eq!(row_total(&view.allocations, &view.principals)?, 100);
        nav_overlay_source_root_v2(
            &c.id,
            &l.nav_proof_profiles[0].valuation_unit_id,
            &view.allocations,
            &view.principals,
        )
        .map_err(codec)
    };
    let mut roots = vec![];
    for reverse in [false, true] {
        let mut l = c.l.clone();
        if reverse {
            let routes = l
                .pftl_uniswap_routes
                .iter()
                .rev()
                .cloned()
                .collect::<Vec<_>>();
            let sources = l
                .pftl_uniswap_source_custody
                .iter()
                .rev()
                .cloned()
                .collect::<Vec<_>>();
            l.pftl_uniswap_routes = ledger_vec(routes);
            l.pftl_uniswap_source_custody = ledger_vec(sources);
        }
        assert_eq!(read(&l, &[]).unwrap_err().0, BACKING);
        let s = l
            .pftl_uniswap_source_custody
            .iter_mut()
            .find(|s| s.route_id == "second")
            .unwrap();
        s.principal_atoms = 40;
        s.principal_by_height.insert(924, 40);
        let extra = AssetOrchardAssetBalance {
            asset_id: s.asset_id.clone(),
            live_total: 1,
            ingress_total: 1,
            egress_total: 0,
        };
        assert_eq!(read(&l, &[extra]).unwrap_err().0, BACKING);
        roots.push(read(&l, &[]).unwrap());
    }
    assert_eq!(roots[0], roots[1]);
}
#[test]
fn n11_predecessor_and_continuing_expiry() {
    let mut c = Chain::setup();
    c.freeze(1000);
    assert_eq!(
        c.submit(9, 920, 1000, 1005, 100_000, 101_000)
            .unwrap_err()
            .0,
        PREV
    );
    let mut missing = c.clone();
    missing.l.nav_reserve_packets.retain(|p| p.epoch != 7);
    assert_eq!(
        missing
            .submit(8, 920, 1000, 1005, 100_000, 101_000)
            .unwrap_err()
            .0,
        PREV
    );
    assert_eq!(
        c.submit(8, 920, 960, 965, 100_000, 101_000).unwrap_err().0,
        "nav_overlay_cutoff_regressed"
    );
    c.submit(8, 920, 1000, 1005, 100_000, 101_000).unwrap();
    c.l.vault_bridge_receipts[0].expires_at_height = 1008;
    assert_eq!(c.finish(1010).unwrap_err().0, STALE);
    assert_eq!(c.l.nav_assets[0].finalized_epoch, 7);
}
#[test]
fn n12_g02_challenge_and_pending_downgrade() {
    let mut c = Chain::setup();
    c.freeze(1000);
    c.submit(8, 920, 1000, 1005, 100_000, 101_000).unwrap();
    let p = c.l.nav_reserve_packets.last_mut().unwrap();
    p.submitted_at_height = 890;
    let challenge = Op::NavReserveChallenge(NavReserveChallengeOperation {
        challenger: c.owner.clone(),
        asset_id: c.id.clone(),
        epoch: 8,
        reserve_packet_hash: p.reserve_packet_hash.clone(),
        challenge_hash: "ba".repeat(48),
        bond: 10,
    });
    let mut old = c.clone();
    old.tx(challenge.clone(), GATE - 1).unwrap();
    assert!(old.l.nav_assets[0].halted);
    assert_eq!(old.l.accounts[0].balance + 10, c.l.accounts[0].balance);
    let before = c.l.clone();
    assert_eq!(
        c.tx(challenge, GATE).unwrap_err().0,
        "nav_packet_consensus_verified"
    );
    assert_eq!(c.finish(GATE).unwrap_err().0, RESUBMIT);
    assert_eq!(before, c.l);
}
#[test]
fn n13_eligible_date_changes_only_next_root() {
    let mut c = Chain::epoch8();
    let route_hash = pftl_uniswap_route_state_hash(&c.l.pftl_uniswap_routes[0]);
    let frozen = c.l.nav_cutoff.clone();
    let mut roots = vec![];
    for t in [950, 951] {
        let s = &mut c.l.pftl_uniswap_source_custody[0];
        s.principal_by_height = [(t, 1), (924, 1000 * V - 1)].into();
        s.last_principal_update_height = 960;
        for h in [950, 951, 960] {
            if t == 950 {
                append_pftl_uniswap_consensus_receipt(
                    &mut c.l,
                    PftlUniswapReceiptPlan {
                        transition: "redemption_funded",
                        route_id: &c.rid,
                        state_before_hash: format!("{h:096x}"),
                        state_after_hash: "ab".repeat(48),
                        packet_hash: None,
                        burn_event_hash: None,
                        wallet: Some(c.owner.clone()),
                        amount_atoms: Some(1),
                        block_height: h,
                    },
                )
                .unwrap();
            }
        }
        let view = project(&c.l, &c.l.nav_assets[0], 1000, GATE, &[]).unwrap();
        roots.push(
            nav_overlay_source_root_v2(
                &c.id,
                &c.l.nav_proof_profiles[0].valuation_unit_id,
                &[],
                &view.principals,
            )
            .unwrap(),
        );
        assert_eq!(
            route_hash,
            pftl_uniswap_route_state_hash(&c.l.pftl_uniswap_routes[0])
        );
        assert_eq!(frozen, c.l.nav_cutoff);
    }
    assert_ne!(roots[0], roots[1]);
}

#[test]
fn n15_gross_equality_recovery_and_no_route_reset() {
    let mut c = Chain::traded();
    c.issue(1026, 3000).unwrap();
    c.release(1027, 1026);
    assert_eq!(c.flow().flow_in + c.flow().flow_out, 10_000_000_000);
    c.rotate(1028).unwrap();
    let old = c.l.clone();
    assert_eq!(c.redeem(1029, 10, 1).unwrap_err().0, VOLUME);
    assert_eq!(old, c.l);
    assert_eq!(c.issue(1030, 10).unwrap_err().0, VOLUME);
    assert!(c.l.pftl_uniswap_source_custody[1]
        .reservation_escrows
        .contains_key(&format!("{:096x}", 1030)));
    c.release(1031, 1030);
    c.refresh(1040, 107_000);
    assert_eq!(c.flow(), Counters::default());
    c.issue(1050, 10).unwrap();
}

#[test]
fn n16_window_expiry_and_refresh() {
    let mut c = Chain::traded();
    c.clone().issue(1100, 10).unwrap();
    assert_eq!(c.issue(1101, 10).unwrap_err().0, "nav_price_window_expired");
    c.release(1101, 1101);
    c.refresh(1101, 104_000);
    c.issue(1111, 10).unwrap();
}
#[test]
fn fee_schedule_v1_reserve_checks_cutoff_before_proof() {
    let _pin = crate::tests::pin_historical_fixture();
    let mut c = Chain::setup();
    let cutoff = 1000;
    c.freeze(cutoff);
    c.l.nav_assets[0].reserve_operator = c.owner.clone();
    let values = c.values(8, 920, cutoff, 100_000);
    let mut op = c.proposal(&values, cutoff + 1, 101_000).unwrap();
    op.submitter = c.owner.clone();
    let key = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[0x63; 32]);
    let rules = rules()
        .with_rejected_tx_fee_activation_height(Some(1))
        .with_fee_schedule_v1_activation_height(Some(1));
    let run = |op, height| {
        let tx = signed_asset_transaction(
            &c.g,
            &key,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            40_000,
            c.l.account(&c.owner).unwrap().sequence + 1,
            Op::NavReserveSubmit(op),
        );
        let mut ledger = c.l.clone();
        crate::SP1_VERIFY_CALLS.set(0);
        let receipt =
            execute_asset_transaction_with_compatibility(&c.g, &mut ledger, &tx, height, rules);
        let receipt =
            claim_rejected_asset_transaction_fee(&c.g, &mut ledger, &tx, receipt, height, rules);
        (receipt, ledger, crate::SP1_VERIFY_CALLS.get())
    };
    let last = cutoff + MAX_SUBMISSION_LAG_BLOCKS;
    let (receipt, ledger, calls) = run(op.clone(), last);
    assert_eq!(receipt.code, "tec_invalid_proof");
    assert_eq!((calls, receipt.fee_burned), (1, 40_000));
    assert!(receipt.minimum_fee > 0);
    assert_eq!(ledger.account(&c.owner).unwrap().sequence, 1);

    let mut wrong_root = op.clone();
    wrong_root.source_root = "11".repeat(48);
    for (op, height, code) in [
        (op.clone(), last + 1, "nav_cutoff_lag_invalid"),
        (op, cutoff, "nav_cutoff_lag_invalid"),
        (wrong_root, last, "nav_reserve_source_root_mismatch"),
    ] {
        let (receipt, ledger, calls) = run(op, height);
        assert_eq!(receipt.code, code);
        assert_eq!((calls, receipt.fee_charged, receipt.fee_burned), (0, 0, 0));
        assert_eq!(receipt.minimum_fee, 0);
        assert_eq!(ledger, c.l);
    }
}

#[test]
fn n17_lag_eviction_restore_corruption() {
    let mut c = Chain::setup();
    c.freeze(1000);
    for h in [1000, 1001, 1010, 1011] {
        let result = c.clone().submit(8, 920, 1000, h, 100_000, 101_000);
        if h == 1000 || h == 1011 {
            assert_eq!(result.unwrap_err().0, "nav_cutoff_lag_invalid")
        } else {
            result.unwrap()
        }
    }
    c.submit(8, 920, 1000, 1010, 100_000, 101_000).unwrap();
    for h in 1001..1015 {
        c.freeze(h)
    }
    assert_eq!(c.l.nav_ancestors.len(), 10);
    assert!(!c.l.nav_ancestors.contains_key("1000"));
    c.l = serde_json::from_slice(&serde_json::to_vec(&c.l).unwrap()).unwrap();
    let mut bad = c.clone();
    let k = &bad.l.nav_reserve_packets.last().unwrap().packet_id;
    bad.l.nav_cutoff.get_mut(k).unwrap().ancestor_ledger_root = "aa".repeat(48);
    assert_eq!(bad.finish(1015).unwrap_err().0, INVALID);
    let mut expired = c.clone();
    let key = expired
        .l
        .nav_reserve_packets
        .last()
        .unwrap()
        .packet_id
        .clone();
    let id = expired.l.nav_cutoff.get(&key).unwrap().snapshot_id.clone();
    expired.freeze(1099);
    assert!(expired.l.nav_cutoff.get(&key).unwrap().pinned);
    expired.freeze(1100);
    let s = expired.l.nav_cutoff.get(&key).unwrap();
    assert_eq!(s.snapshot_id, id);
    assert!(!s.pinned && s.allocations.is_empty() && s.principals.is_empty());
    assert_eq!(
        expired.finish(1101).unwrap_err().0,
        "nav_price_window_expired"
    );
    c.finish(1015).unwrap();
}
#[test]
fn n17_builder_projects_finalized_parent_before_speculative_changes() {
    let mut chain = Chain::setup();
    let mut trial = chain.l.clone();
    trial.nav_assets.clear();
    let root = format!("{:096x}", 1000);
    checkpoint_nav_parent_into(&chain.l, &mut trial, &[], 1000, &root, GATE);
    chain.freeze(1000);
    assert_eq!(chain.l.nav_ancestors, trial.nav_ancestors);
    assert!(!trial.nav_ancestors.get("1000").unwrap().assets.is_empty());
}

#[test]
fn n18_in_flight_rollover() {
    let base = Chain::traded();
    for trade in [0, 1042, 1045] {
        let mut c = base.clone();
        c.freeze(1040);
        if trade == 1042 {
            c.issue(trade, 500).unwrap();
            c.release(trade, trade)
        }
        c.submit(9, 1040, 1040, 1043, 104_000, 104_000).unwrap();
        if trade == 1045 {
            c.issue(trade, 500).unwrap();
            c.release(trade, trade)
        }
        c.finish(1048).unwrap();
        c.rotate(1048).unwrap();
        let delta = if trade == 0 { 0 } else { 500 * V };
        assert_eq!(c.l.nav_assets[0].circulating_supply, 104_000 * V + delta);
        assert_eq!(
            c.l.nav_reserve_packets.last().unwrap().circulating_supply,
            104_000 * V
        );
        assert_eq!(c.flow().flow_in, u128::from(delta));
        assert_eq!(c.flow().flow_out, 0);
    }
}

fn direct_retirement() -> Chain {
    let mut c = Chain::setup();
    c.l.trustlines[0].balance -= 100 * V;
    let a = c.allocation(0);
    c.freeze(1000);
    let nav = &c.l.nav_assets[0];
    c.tx(
        Op::NavMintAtNav(NavMintAtNavOperation {
            issuer: nav.issuer.clone(),
            to: c.owner.clone(),
            asset_id: c.id.clone(),
            amount: 100 * V,
            epoch: 7,
            reserve_packet_hash: nav.finalized_reserve_packet_hash.clone(),
            settlement_asset_id: c.family.clone(),
            settlement_bucket_id: a.bucket_id,
            settlement_allocation_id: a.allocation_id,
            settlement_amount_atoms: 100 * V,
        }),
        1003,
    )
    .unwrap();
    c.submit(8, 920, 1000, 1005, 100_000, 101_000).unwrap();
    c.finish(1010).unwrap();
    c.rotate(1010).unwrap();
    c
}
#[test]
fn n19_retirement_race_and_impairment() {
    let mut c = direct_retirement();
    let s =
        c.l.nav_cutoff
            .get(&c.l.nav_reserve_packets.last().unwrap().packet_id)
            .unwrap();
    assert!(s.allocations.is_empty());
    assert_eq!(s.cutoff_issued_inventory, 100_900 * V);
    assert_eq!(c.flow().credit, 100_000_000);
    assert_eq!(c.flow().shares_added, 0);
    assert_eq!(c.l.nav_assets[0].circulating_supply, 101_000 * V);
    let next = select(
        project(&c.l, &c.l.nav_assets[0], 1040, GATE, &[]).unwrap(),
        1000,
        1040,
    )
    .unwrap();
    assert_eq!(next.allocations.len(), 1);
    assert_eq!(next.allocations[0].retired_at_height, 1003);
    let old = c.flow();
    c.rotate(1011).unwrap();
    assert_eq!(c.flow(), old);
    let mut slash = c.clone();
    let bucket = c.l.vault_bridge_bucket_states[0].clone();
    let incident = Op::VaultBridgeBucketImpair(VaultBridgeBucketImpairOperation {
        operator: c.l.nav_assets[1].issuer.clone(),
        asset_id: c.family.clone(),
        bucket_id: bucket.bucket_id.clone(),
        updated_counted_value_atoms: bucket.counted_value_atoms / 2,
        impairment_factor_bps: 5000,
        reason_hash: "bc".repeat(48),
        policy_hash: bucket.policy_hash.clone(),
    });
    slash.tx(incident, 1012).unwrap();
    assert!(slash.l.nav_flow.get(&slash.id).unwrap().impaired);
    assert_eq!(slash.redeem(1013, 10, 0).unwrap_err().0, LOSS);
    slash.l.vault_bridge_bucket_states[0] = bucket;
    slash.l.vault_bridge_receipts[0] = c.l.vault_bridge_receipts[0].clone();
    slash
        .tx(
            Op::NavHalt(NavHaltOperation {
                issuer: c.l.nav_assets[0].issuer.clone(),
                asset_id: c.id.clone(),
                halted: false,
                reason: String::new(),
            }),
            1014,
        )
        .unwrap();
    assert_eq!(slash.redeem(1015, 10, 0).unwrap_err().0, LOSS);
    slash.refresh(1040, 101_000);
    assert!(!slash.l.nav_flow.get(&slash.id).unwrap().impaired);
    c.l.pftl_uniswap_source_custody[0].principal_atoms -= 1;
    assert_eq!(
        active(
            &c.l,
            &c.l.nav_assets[0],
            1012,
            GATE,
            BackingContext::default()
        )
        .unwrap_err()
        .0,
        LOSS
    );
}

#[test]
fn n20_dust_slots_and_reconciliation() {
    let s = Snapshot {
        verified_net_assets: 1_000_000,
        total_assets: 1_000_000,
        nav_per_unit: 1,
        ..Default::default()
    };
    let p = NavOverlayPolicyV1::live_for_scale(1).unwrap();
    let stage = |prior: &Flow, amount: u64| -> Check<Flow> {
        let mut f = prior.clone();
        admit(
            &mut f,
            "fresh".into(),
            1001,
            amount,
            amount,
            1,
            MIN_INTAKE_WHOLE_UNITS,
        )?;
        f.counters = combine(
            f.counters,
            Counters {
                credit: amount.into(),
                flow_in: amount.into(),
                ..Default::default()
            },
            false,
        )?;
        projected(&s, f.counters, &p, 1, 0, None)?;
        Ok(f)
    };
    let empty = Flow::default();
    assert_eq!(stage(&empty, 10_001).unwrap_err().0, VOLUME);
    assert_eq!(stage(&empty, 9).unwrap_err().0, INTAKE);
    let mut f = stage(&empty, 10).unwrap();
    assert_eq!(stage(&f, 9).unwrap_err().0, INTAKE);
    consume(&mut f, "fresh", 9);
    assert_eq!(f.unreconciled["fresh"].1, 1);
    let mut c = Chain::epoch8();
    let f = c.l.nav_flow.get_mut(&c.id).unwrap();
    for i in 0..MAX_OVERLAY_ROWS {
        f.unreconciled.insert(i.to_string(), (995, 1));
    }
    let before = f.clone();
    assert_eq!(stage(f, 10).unwrap_err().0, INTAKE);
    assert_eq!(before, *f);
    c.refresh(1040, 101_000);
    assert!(c.l.nav_flow.get(&c.id).unwrap().unreconciled.is_empty());
    c.issue(1050, 10).unwrap();
}
#[test]
fn n21_same_block_gross_and_exposure() {
    let mut c = Chain::epoch8();
    let f = c.l.nav_flow.get_mut(&c.id).unwrap();
    f.counters.flow_in += 9_980_000_000;
    c.issue(1012, 10).unwrap();
    c.release(1012, 1012);
    c.redeem(1012, 10, 1).unwrap();
    let d = c.flow();
    assert_eq!(d.flow_in + d.flow_out, 10_000_000_000);
    assert_eq!(d.flow_in - d.flow_out, 9_980_000_000);
    let before = c.l.pftl_uniswap_source_custody[1].clone();
    assert_eq!(c.issue_order(1012, 5100, 10).unwrap_err().0, VOLUME);
    assert_eq!(c.flow(), d);
    assert_eq!(
        before.principal_by_height,
        c.l.pftl_uniswap_source_custody[1].principal_by_height
    );
    c.release(1012, 5100);
    let p = NavOverlayPolicyV1::live_for_scale(1).unwrap();
    let s = Snapshot {
        verified_net_assets: 100_000,
        overlay_value: 9995,
        total_assets: 109_995,
        ..Default::default()
    };
    let add = Counters {
        credit: 10,
        flow_in: 10,
        ..Default::default()
    };
    assert_eq!(
        projected(&s, add, &p, 1, 0, None).unwrap_err().0,
        "nav_overlay_live_limit_exceeded"
    );
    assert_eq!(
        projected(
            &s,
            combine(d, add, false).unwrap(),
            &NavOverlayPolicyV1::live_for_scale(V).unwrap(),
            1,
            0,
            None
        )
        .unwrap_err()
        .0,
        VOLUME
    );
}
#[test]
fn n22_claim_survives_refresh_settles_once() {
    let mut c = direct_retirement();
    let nav = &c.l.nav_assets[0];
    c.tx(
        Op::NavRedeemAtNav(NavRedeemAtNavOperation {
            owner: c.owner.clone(),
            issuer: nav.issuer.clone(),
            asset_id: c.id.clone(),
            amount: 100 * V,
            epoch: 8,
            reserve_packet_hash: nav.finalized_reserve_packet_hash.clone(),
        }),
        1013,
    )
    .unwrap();
    assert_eq!(c.l.nav_assets[0].circulating_supply, 100_900 * V);
    assert_eq!(c.flow().flow_out, 100_000_000);
    assert_eq!(c.flow().debit, 100_000_000);
    let n = c.l.nav_flow.get(&c.id).unwrap().counters;
    c.refresh(1040, 100_900);
    let a = &c.l.vault_bridge_allocations[1];
    let settle = Op::NavRedeemSettle(NavRedeemSettleOperation {
        issuer: c.l.nav_assets[0].issuer.clone(),
        asset_id: c.id.clone(),
        redemption_id: c.l.nav_redemptions[0].redemption_id.clone(),
        settlement_receipt_hash: "fa".repeat(48),
        settlement_asset_id: c.family.clone(),
        settlement_bucket_id: a.bucket_id.clone(),
        settlement_allocation_id: a.allocation_id.clone(),
        settlement_amount_atoms: 100 * V,
    });
    let line = TrustLine::new(
        c.owner.clone(),
        c.l.nav_assets[1].issuer.clone(),
        c.family.clone(),
        1000 * V,
        0,
    )
    .unwrap();
    c.l.trustlines.push(line);
    c.tx(settle.clone(), 1150).unwrap();
    assert_eq!(c.l.nav_assets[0].circulating_supply, 100_900 * V);
    assert_eq!(c.l.nav_flow.get(&c.id).unwrap().counters, n);
    assert_eq!(c.l.vault_bridge_allocations[1].last_release_height, 1150);
    assert_eq!(c.l.vault_bridge_allocations[1].released_atoms, 100 * V);
    let before = c.l.clone();
    assert!(c.tx(settle, 1151).is_err());
    assert_eq!(before, c.l);
}

#[test]
fn legacy_prices_survive_overlay_activation() {
    for kind in [
        None,
        Some(NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT),
        Some(NAV_PROFILE_VERIFIER_SP1_GROTH16),
    ] {
        let mut c = Chain::epoch8();
        match kind {
            Some(kind) => c.l.nav_proof_profiles[0].verifier_kind = kind.into(),
            None => c.l.nav_assets[0].proof_profile = "legacy".into(),
        }
        c.l.nav_flow.clear();
        c.l.nav_cutoff.clear();
        c.l.nav_assets[0].active_cutoff_snapshot_id = None;
        let route = &c.l.pftl_uniswap_routes[0];
        for issue in [true, false] {
            assert!(
                private_guard(Some(&c.g), &c.l, route, 1011, rules(), &[], issue)
                    .unwrap()
                    .is_none()
            );
        }
        c.issue(1012, 10).unwrap();
        assert!(c.l.pftl_uniswap_source_custody[1]
            .principal_by_height
            .is_empty());
        c.release(1013, 1012);
        c.redeem(1014, 10, 1).unwrap();
        let nav = &c.l.nav_assets[0];
        c.tx(
            Op::NavRedeemAtNav(NavRedeemAtNavOperation {
                owner: c.owner.clone(),
                issuer: nav.issuer.clone(),
                asset_id: c.id.clone(),
                amount: V,
                epoch: 8,
                reserve_packet_hash: nav.finalized_reserve_packet_hash.clone(),
            }),
            1015,
        )
        .unwrap();
        assert_eq!(c.l.nav_redemptions.len(), 1);
        assert!(c.l.nav_flow.is_empty());
    }
}

#[test]
fn private_price_gate_uses_genesis_first() {
    let mut c = Chain::epoch8();
    let route = &c.l.pftl_uniswap_routes[0];
    c.g.navcoin_overlay_guardrails_v1_activation_height = Some(1200);
    assert!(
        private_guard(Some(&c.g), &c.l, route, 1011, rules(), &[], true)
            .unwrap()
            .is_none()
    );
    c.g.navcoin_overlay_guardrails_v1_activation_height = Some(GATE);
    let late = rules().with_navcoin_overlay_guardrails_v1_activation_height(Some(1200));
    assert_eq!(
        private_guard(Some(&c.g), &c.l, route, 1011, late, &[], true)
            .unwrap_err()
            .0,
        BACKING
    );
}

#[test]
fn excluded_lots_do_not_require_fresh_backing() {
    for t in [899, 930] {
        let mut c = Chain::setup_with_allocation(Some(t));
        c.l.vault_bridge_receipts[0].expires_at_height = 970;
        c.freeze(1000);
        assert_eq!(
            c.submit(8, 920, 1000, 1004, 100_000, 101_000)
                .unwrap_err()
                .0,
            STALE
        );
        c.submit(8, 930, 1000, 1004, 101_000, 101_000).unwrap();
        c.finish(1010).unwrap();
        assert_eq!(
            c.l.nav_reserve_packets
                .last()
                .unwrap()
                .consensus_overlay_value,
            0
        );
        assert!(c.l.nav_flow.get(&c.id).unwrap().backing_expiry.is_empty());
    }
}

impl Chain {
    // Start at the finalized Arc evidence boundary, as in setup(). Exercise
    // the actual receipt, claim and settlement operations from here on.
    fn deposit(&mut self, amount: u64, expiry: u64, salt: u64) -> VaultBridgeDepositRecord {
        let mut d = self.l.vault_bridge_deposits[0].clone();
        let e = &mut d.evidence;
        e.nonce = format!("{salt:064x}");
        e.tx_hash = format!("{salt:064x}");
        e.pftl_recipient = self.owner.clone();
        e.pftl_recipient_hash = vault_bridge_pftl_recipient_hash(&self.owner).unwrap();
        e.amount_atoms = amount;
        e.deposit_id = vault_bridge_deposit_id(e).unwrap();
        d.evidence_root = vault_bridge_deposit_evidence_root(e).unwrap();
        d.submitted_at_height = 1001;
        d.finalized_at_height = 1005;
        d.expires_at_height = expiry;
        d.validate().unwrap();
        self.l.vault_bridge_deposits.push(d.clone());
        d
    }
    fn count(&mut self, d: &VaultBridgeDepositRecord, h: u64) -> Check<()> {
        let e = &d.evidence;
        let operator = self.l.nav_assets[1].issuer.clone();
        self.tx(
            Op::VaultBridgeReceiptSubmit(VaultBridgeReceiptSubmitOperation {
                operator: operator.clone(),
                asset_id: self.family.clone(),
                source_domain: e.source_domain(),
                source_asset: e.source_asset_ref(),
                claim_type: VAULT_BRIDGE_CLAIM_TYPE_BRIDGE_DEPOSIT.into(),
                amount_atoms: e.amount_atoms,
                source_tx_or_attestation: e.source_tx_or_attestation(),
                finality_ref: e.finality_ref(),
                vault_id: e.vault_id(),
                policy_hash: d.policy_hash.clone(),
                expires_at_height: d.expires_at_height,
                bridge_deposit_evidence: Some(e.clone()),
            }),
            h,
        )?;
        self.tx(
            Op::VaultBridgeReceiptCount(VaultBridgeReceiptCountOperation {
                operator,
                asset_id: self.family.clone(),
                receipt_id: self
                    .l
                    .vault_bridge_receipts
                    .last()
                    .unwrap()
                    .receipt_id
                    .clone(),
                haircut_bps: 0,
                counted_value_atoms: e.amount_atoms,
                evidence_root: d.evidence_root.clone(),
                policy_hash: d.policy_hash.clone(),
            }),
            h + 1,
        )
    }
    fn claim_deposit(&mut self, d: &VaultBridgeDepositRecord, h: u64) -> Check<()> {
        self.tx(
            Op::VaultBridgeDepositClaim(VaultBridgeDepositClaimOperation {
                claimer: self.owner.clone(),
                asset_id: self.family.clone(),
                evidence_root: d.evidence_root.clone(),
                policy_hash: d.policy_hash.clone(),
                route_epoch: 0,
                recipient: self.owner.clone(),
                amount_atoms: d.evidence.amount_atoms,
            }),
            h,
        )
    }
    fn holder_line(&mut self) {
        let line = TrustLine::new(
            self.owner.clone(),
            self.l.nav_assets[1].issuer.clone(),
            self.family.clone(),
            200_000 * V,
            0,
        )
        .unwrap();
        self.l.trustlines.push(line);
    }
    fn set_factor(&mut self, h: u64, value: u64, factor: u64) -> Check<()> {
        let b = &self.l.vault_bridge_bucket_states[0];
        self.tx(
            Op::VaultBridgeBucketImpair(VaultBridgeBucketImpairOperation {
                operator: self.l.nav_assets[1].issuer.clone(),
                asset_id: self.family.clone(),
                bucket_id: b.bucket_id.clone(),
                updated_counted_value_atoms: value,
                impairment_factor_bps: factor,
                reason_hash: "bc".repeat(48),
                policy_hash: b.policy_hash.clone(),
            }),
            h,
        )
    }
}

#[test]
fn contributing_bucket_recovery_and_independent_settlement() {
    let mut c = Chain::epoch8();
    c.holder_line();
    // A second policy on the same family has independent claims and issuance.
    let mut profile = c.l.nav_proof_profiles[1].clone();
    profile.profile_id = "d1".repeat(48);
    profile.vault_bridge_route_policy_hash = "d2".repeat(48);
    let policy = profile.vault_bridge_route_policy_hash.clone();
    c.l.nav_proof_profiles.push(profile);
    let mut d = c.deposit(50_000 * V, 2200, 11);
    d.policy_hash = policy;
    *c.l.vault_bridge_deposits.last_mut().unwrap() = d.clone();
    c.claim_deposit(&d, 1011).unwrap();
    let second = c.l.vault_bridge_bucket_states[1].bucket_id.clone();
    c.l.asset_definitions[3].source_bucket_id = second.clone();
    let issuer = c.l.nav_assets[1].issuer.clone();
    let nav = &mut c.l.nav_assets[1];
    nav.finalized_epoch = 1;
    nav.finalized_at_height = 1011;
    nav.finalized_reserve_packet_hash = "ab".repeat(48);
    nav.nav_per_unit = V;
    c.tx(
        Op::VaultBridgeBurnToRedeem(VaultBridgeBurnToRedeemOperation {
            venue: None,
            owner: c.owner.clone(),
            issuer: issuer.clone(),
            asset_id: c.family.clone(),
            bucket_id: second,
            amount_atoms: 10 * V,
            epoch: 1,
            reserve_packet_hash: "ab".repeat(48),
            destination_ref: format!(
                "evm-erc20:{}:0x{}",
                d.evidence.source_chain_id,
                "44".repeat(20)
            ),
        }),
        1012,
    )
    .unwrap();
    c.set_factor(1013, 25_000 * V, 5000).unwrap();
    assert!(c.l.nav_assets[0].halted);
    c.tx(
        Op::VaultBridgeRedeemSettle(VaultBridgeRedeemSettleOperation {
            issuer_or_redemption_account: issuer,
            asset_id: c.family.clone(),
            redemption_id: c.l.vault_bridge_redemptions[0].redemption_id.clone(),
            settlement_receipt_hash: "88".repeat(48),
            settled_atoms: 10 * V,
            withdrawal_observations: vec![],
        }),
        1014,
    )
    .unwrap();
    assert_eq!(c.l.vault_bridge_redemptions[0].settled_atoms, 10 * V);
    let d = c.deposit(25_000 * V, 2200, 12);
    c.count(&d, 1015).unwrap();
    assert_eq!(
        c.l.vault_bridge_bucket_states[0].impairment_factor_bps,
        10_000
    );
    c.set_factor(1017, 50_000 * V, 10_000).unwrap();
    assert_eq!(
        c.l.vault_bridge_bucket_states[0].status,
        VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
    );
    assert_eq!(
        c.l.vault_bridge_receipts[0].status,
        VAULT_BRIDGE_RECEIPT_STATUS_COUNTED
    );
    assert_eq!(c.l.nav_flow.get(&c.id).unwrap().impaired_at_height, 1013);
    c.tx(
        Op::NavHalt(NavHaltOperation {
            issuer: c.l.nav_assets[0].issuer.clone(),
            asset_id: c.id.clone(),
            halted: false,
            reason: String::new(),
        }),
        1018,
    )
    .unwrap();
    assert_eq!(c.redeem(1019, 10, 0).unwrap_err().0, LOSS);
    c.refresh(1040, 101_000);
    c.issue(1050, 10).unwrap();
    assert_eq!(c.flow().credit, u128::from(10 * V));
}

#[test]
fn impaired_bucket_accepts_claim_and_resumes_same_series_after_reproof() {
    let mut c = Chain::epoch8();
    c.holder_line();
    let bucket = c.l.vault_bridge_bucket_states[0].bucket_id.clone();
    c.set_factor(1011, 50_000 * V, 10_000).unwrap();
    assert!(c.l.nav_assets[0].halted);
    let fresh = c.deposit(10 * V, 2200, 18);
    c.claim_deposit(&fresh, 1012).unwrap();
    assert_eq!(
        c.l.vault_bridge_bucket_states[0].status,
        VAULT_BRIDGE_BUCKET_STATUS_IMPAIRED
    );
    c.set_factor(1013, 50_010 * V, 10_000).unwrap();
    c.tx(
        Op::NavHalt(NavHaltOperation {
            issuer: c.l.nav_assets[0].issuer.clone(),
            asset_id: c.id.clone(),
            halted: false,
            reason: String::new(),
        }),
        1014,
    )
    .unwrap();
    assert_eq!(c.issue(1015, 10).unwrap_err().0, LOSS);
    c.release(1016, 1015);
    c.refresh(1040, 101_000);
    c.issue(1050, 10).unwrap();
    let flow = c.l.nav_flow.get(&c.id).unwrap();
    assert!(!flow.impaired);
    assert!(flow.backing_expiry.contains_key(&bucket));
    assert_eq!(c.flow().credit, u128::from(10 * V));
}

#[test]
fn expired_receipts_admit_fresh_ingress_without_redating_old_claims() {
    let mut c = Chain::epoch8();
    c.holder_line();
    let bucket = c.l.vault_bridge_bucket_states[0].bucket_id.clone();
    let short = c.deposit(10 * V, 1015, 15);
    let unchanged = c.l.clone();
    assert_eq!(c.claim_deposit(&short, 1011).unwrap_err().0, BACKING);
    assert_eq!(c.l, unchanged);
    c.l.vault_bridge_receipts[0].expires_at_height = 1012;
    c.l.nav_flow
        .get_mut(&c.id)
        .unwrap()
        .backing_expiry
        .insert(bucket.clone(), 1012);
    let fresh = c.deposit(50_000 * V, 2200, 16);
    c.count(&fresh, 1013).unwrap();
    c.claim_deposit(&fresh, 1015).unwrap();
    assert_eq!(c.l.vault_bridge_receipts[0].expires_at_height, 1012);
    assert_eq!(
        active(
            &c.l,
            &c.l.nav_assets[0],
            1016,
            GATE,
            BackingContext::default()
        )
        .unwrap_err()
        .0,
        STALE
    );

    // The spent claim no longer contributes once its full release and
    // matching bucket debit are recorded. Only the fresh receipts qualify.
    let nav = &mut c.l.nav_assets[1];
    nav.finalized_epoch = 1;
    nav.finalized_at_height = 1015;
    nav.finalized_reserve_packet_hash = "ab".repeat(48);
    nav.nav_per_unit = V;
    let issuer = nav.issuer.clone();
    c.tx(
        Op::VaultBridgeBurnToRedeem(VaultBridgeBurnToRedeemOperation {
            venue: None,
            owner: c.owner.clone(),
            issuer: issuer.clone(),
            asset_id: c.family.clone(),
            bucket_id: bucket.clone(),
            amount_atoms: 50_000 * V,
            epoch: 1,
            reserve_packet_hash: "ab".repeat(48),
            destination_ref: format!(
                "evm-erc20:{}:0x{}",
                fresh.evidence.source_chain_id,
                "44".repeat(20)
            ),
        }),
        1016,
    )
    .unwrap();
    c.tx_with_rules(
        Op::VaultBridgeRedeemSettle(VaultBridgeRedeemSettleOperation {
            issuer_or_redemption_account: issuer,
            asset_id: c.family.clone(),
            redemption_id: c.l.vault_bridge_redemptions[0].redemption_id.clone(),
            settlement_receipt_hash: "87".repeat(48),
            settled_atoms: 50_000 * V,
            withdrawal_observations: vec![],
        }),
        1017,
        rules().with_pfusdc_source_series_activation_height(Some(1017)),
    )
    .unwrap();
    let fresh = c.deposit(10 * V, 2400, 17);
    c.claim_deposit(&fresh, 1018).unwrap();
    assert_eq!(
        c.l.nav_flow.get(&c.id).unwrap().backing_expiry[&bucket],
        2200
    );
    c.issue(1019, 10).unwrap();
}

#[path = "nav_provenance_tests.rs"]
mod source_tests;

#[test]
fn native_market_retains_reconciled_principal_once_when_paused() {
    let mut c = Chain::setup();
    let r = &mut c.l.pftl_uniswap_routes[0];
    r.route_trust_class = NATIVE_ONLY.into();
    r.ethereum_chain_id = 0;
    r.handoff_controller.clear();
    r.paused = true;
    let v2 = r.v2.as_mut().unwrap();
    v2.outbound_verification_class = NATIVE_ONLY.into();
    v2.return_verification_class = NATIVE_ONLY.into();
    // Move 100,999 units from the holder to the locked owner balance.
    v2.locked_owner_atoms = Some(100_999 * V);
    r.pftl_spendable_supply_atoms = V;
    r.authorized_valid_supply_atoms = V;
    r.native_spendable_balances_atoms.insert(c.owner.clone(), V);
    c.l.trustlines[0].balance = V;
    c.freeze(1050);
    let v = c.values(8, 1049, 1050, 100_000);
    let s = nav_subscription_reserve_overlay_v2(&c.l, &v, GATE, 1051).unwrap();
    assert_eq!(s.principals.len(), 1);
    assert_eq!(s.overlay_value, 1000 * V);
    assert_eq!(s.total_assets, 101_000 * V);
    assert_eq!(s.cutoff_issued_inventory, 101_000 * V);
    assert!(c.submit(8, 1049, 1050, 1051, 100_000, 1).is_err());
}

#[test]
fn native_market_retirement_allows_next_zero_supply_reading() {
    let mut c = Chain::setup();
    let (_, mut l, mut redeem) = crate::native_pilot_tests::holding();
    // Keep a real pinned predecessor from the overlay lifecycle fixture.
    let id = &c.id;
    assert_eq!(l.nav_assets[0].asset_id, *id);
    l.nav_proof_profiles = c.l.nav_proof_profiles.clone();
    l.nav_reserve_packets = c.l.nav_reserve_packets.clone();
    l.nav_cutoff = c.l.nav_cutoff.clone();
    l.nav_flow = c.l.nav_flow.clone();
    let predecessor = &c.l.nav_assets[0];
    l.nav_assets[0].proof_profile = predecessor.proof_profile.clone();
    l.nav_assets[0].finalized_at_height = predecessor.finalized_at_height;
    l.nav_assets[0].finalized_reserve_packet_hash =
        predecessor.finalized_reserve_packet_hash.clone();
    l.nav_assets[0].active_cutoff_snapshot_id = predecessor.active_cutoff_snapshot_id.clone();
    let issuer = l.nav_assets[0].issuer.clone();
    let source = l.pftl_uniswap_source_custody[0].asset_id.clone();
    l.asset_definitions[2].issuer = "cash-issuer".into();
    l.trustlines[1].issuer = "cash-issuer".into();
    l.trustlines
        .push(TrustLine::new(&issuer, "cash-issuer", &source, 20 * V, 0).unwrap());
    let rid = redeem.route_id.clone();
    let policy = &mut l.pftl_uniswap_routes[0]
        .v2
        .as_mut()
        .unwrap()
        .primary_market_policy;
    policy.pricing_reserve_packet_hash = predecessor.finalized_reserve_packet_hash.clone();
    policy.policy_hash = policy.computed_hash();
    redeem.policy_hash = policy.policy_hash.clone();
    redeem.pricing_reserve_packet_hash = policy.pricing_reserve_packet_hash.clone();
    redeem.expires_at_height = 2000;
    redeem.min_settlement_value_atoms = V;
    let mut policy = policy.clone();
    c.l = l;
    c.tx(Op::PftlUniswapPrimaryRedeem(redeem), 1100).unwrap();
    c.l.pftl_uniswap_routes[0].live_value_enabled = false;
    policy.policy_epoch += 1;
    policy.expires_at_height = 2000;
    policy.policy_hash = policy.computed_hash();
    c.tx(
        Op::PftlUniswapRouteEpochAdvance(PftlUniswapRouteEpochAdvanceOperation {
            operator: issuer,
            route_id: rid,
            prior_route_epoch: 1,
            next_route_epoch: 2,
            next_route_config_digest: "55".repeat(48),
            live_value_enabled: false,
            next_primary_market_policy: policy,
            settlement_source_asset_ids: Some(vec![]),
        }),
        1101,
    )
    .unwrap();
    assert_eq!(c.l.nav_assets[0].circulating_supply, 0);
    assert!(c
        .l
        .nav_flow
        .get(&c.id)
        .is_none_or(|f| f.backing_expiry.is_empty()));
    for epoch in [8, 9] {
        let h = 970 + 20 * epoch;
        c.freeze(h);
        c.submit(epoch, h, h, h + 4, 650, 0).unwrap();
        c.finish(h + 9).unwrap();
        assert_eq!(c.l.nav_assets[0].finalized_epoch, epoch);
    }
}

#[test]
fn native_market_empty_retired_route_no_longer_gates_projection() {
    let mut c = Chain::setup();
    let route = &mut c.l.pftl_uniswap_routes[0];
    route.route_trust_class = NATIVE_ONLY.into();
    route.ethereum_chain_id = 0;
    route.handoff_controller.clear();
    route.live_value_enabled = false;
    route.paused = true;
    let v = route.v2.as_mut().unwrap();
    v.locked_owner_atoms = Some(0);
    v.outbound_verification_class = NATIVE_ONLY.into();
    v.return_verification_class = NATIVE_ONLY.into();
    route.settlement_reserve_atoms = 0;
    let row = &mut c.l.pftl_uniswap_source_custody[0];
    row.principal_atoms = 0;
    row.principal_by_height.clear();
    row.last_principal_update_height = 1000;
    let view = project(&c.l, &c.l.nav_assets[0], 1001, GATE, &[]).unwrap();
    assert!(view.principals.is_empty());
}
