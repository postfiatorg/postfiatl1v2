    const PRICING_ENFORCEMENT_HEIGHT: u64 = 750;

    fn pricing_enforcement_amendment(kind: &str, value: u32) -> GovernanceAmendment {
        GovernanceAmendment {
            amendment_id: format!("{kind}-{value}"),
            chain_id: "postfiat-asset-orchard-pricing-read".to_string(),
            genesis_hash: "00".repeat(48),
            protocol_version: 1,
            instance_id: "pricing-enforcement-instance".to_string(),
            proposal_id: "pricing-enforcement-proposal".to_string(),
            certificate_id: "pricing-enforcement-certificate".to_string(),
            proposer: "validator-0".to_string(),
            validators: vec!["validator-0".to_string()],
            quorum: 1,
            kind: kind.to_string(),
            value,
            activation_height: 0,
            veto_until_height: 0,
            paused: false,
            support: vec!["validator-0".to_string()],
            votes: Vec::new(),
            signed_authorizations: Vec::new(),
        }
    }

    fn governed_pricing_route(base: &str, quote: &str) -> PftlUniswapConsensusRouteState {
        PftlUniswapConsensusRouteState {
            route_id: "a666-pfusdc-route".to_string(),
            route_family: "pftl_uniswap".to_string(),
            route_config_digest: "11".repeat(48),
            route_trust_class: "governed".to_string(),
            native_nav_asset_id: base.to_string(),
            settlement_asset_id: quote.to_string(),
            handoff_controller: "pf-controller".to_string(),
            settlement_adapter: "pf-adapter".to_string(),
            wrapped_navcoin_token: "0x".to_string() + &"22".repeat(20),
            ethereum_chain_id: 1,
            route_supply_cap_atoms: 1_000_000,
            packet_notional_cap_atoms: 1_000,
            latest_finalized_nav_epoch: 7,
            return_finality_blocks: 10,
            live_value_enabled: false,
            ethereum_verification_policy: None,
            authorized_valid_supply_atoms: 0,
            pftl_spendable_supply_atoms: 0,
            native_spendable_balances_atoms: std::collections::BTreeMap::new(),
            ethereum_spendable_supply_atoms: 0,
            other_registered_venue_supply_atoms: 0,
            outstanding_bridge_claims_atoms: 0,
            pending_return_import_claims_atoms: 0,
            settlement_reserve_atoms: 0,
            primary_subscription_nonces: std::collections::BTreeMap::new(),
            export_packets: std::collections::BTreeMap::new(),
            export_nonces: std::collections::BTreeMap::new(),
            return_imports: std::collections::BTreeMap::new(),
            paused: false,
            v2: None,
        }
    }

    fn pricing_enforcement(max_nav_age_blocks: Option<u64>, height: u64) -> Option<AssetOrchardPricingEnforcement> {
        asset_orchard_pricing_enforcement_at(
            &AssetExecutionCompatibility::strict().with_asset_orchard_pricing_enforcement(
                Some(PRICING_ENFORCEMENT_HEIGHT),
                max_nav_age_blocks,
            ),
            height,
        )
    }

    fn pricing_plan_code(
        ledger: &LedgerState,
        verified: &VerifiedAssetOrchardSwap,
        height: u64,
        max_nav_age_blocks: Option<u64>,
    ) -> Option<String> {
        asset_orchard_swap_pricing_plan_with_enforcement(
            ledger,
            verified,
            height,
            pricing_enforcement(max_nav_age_blocks, height),
        )
        .err()
        .map(|error| error.code().to_string())
    }
