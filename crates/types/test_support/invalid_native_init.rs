// Legacy proposal with empty bridge bindings must fail before fee collection.
pub fn invalid_native_init(operator: &str) -> postfiat_types::PftlUniswapRouteInitV2Operation {
    serde_json::from_value(serde_json::json!({
        "operator": operator, "route_id":"NATIVE_ONLY-buyer", "route_config_digest":"ab".repeat(48),
        "native_nav_asset_id":"11".repeat(48), "settlement_asset_id":"22".repeat(48),
        "ethereum_chain_id":0, "handoff_controller":"", "settlement_adapter":"", "wrapped_navcoin_token":"",
        "route_supply_cap_atoms":1000000, "packet_notional_cap_atoms":0, "latest_finalized_nav_epoch":1,
        "return_finality_blocks":0, "route_epoch":1, "live_value_enabled":false,
        "outbound_verification_class":"NATIVE_ONLY", "return_verification_class":"NATIVE_ONLY",
        "ethereum_verification_policy":{"authority_epoch":0, "minimum_confirmations":0,
            "committee_root":vec![0;48],"handoff_controller_code_hash":vec![0;32],
            "wrapped_navcoin_code_hash":vec![0;32]},
        "primary_market_policy":{"policy_epoch":1, "issue_multiplier_bps":10050, "redeem_multiplier_bps":9995,
            "issue_capacity_atoms":1000000, "redeem_capacity_atoms":1000000, "max_order_atoms":1000000,
            "min_order_atoms":1000000, "valid_from_height":1, "expires_at_height":100, "max_nav_age_blocks":80,
            "pricing_nav_epoch":1, "pricing_reserve_packet_hash":"55".repeat(48), "policy_hash":"66".repeat(48)}
    })).unwrap()
}
