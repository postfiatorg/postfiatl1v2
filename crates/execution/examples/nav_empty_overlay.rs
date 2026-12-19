//! Offline profile derivation and Groth16 verification for an issuer without
//! allocations or primary-market principal. The chain checks the actual cutoff.
use postfiat_execution::{
    NavReserveVerifyContext, validate_nav_reserve_public_values_context_v2,
    verify_bounded_sp1_groth16,
};
use postfiat_nav_reserve_protocol::{
    NavOverlayPolicyV1, nav_overlay_source_root_v2,
    nav_reserve_subscription_composite_source_root_v2,
};
use postfiat_types::{
    NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1, NavProfileRegisterOperation, NavReservePublicValuesV1,
    nav_reserve_valuation_unit_id,
};
use serde_json::{Value, json};
use std::{error::Error, io};

fn main() -> Result<(), Box<dyn Error>> {
    let input: Value = serde_json::from_reader(io::stdin().lock())?;
    let registration: NavProfileRegisterOperation =
        serde_json::from_value(input["registration"].clone())?;
    let profile = registration.to_profile()?;
    let unit = "usd_1e6";
    if profile.valuation_unit_id != nav_reserve_valuation_unit_id(unit)?
        || profile.verifier_kind != NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1
        || profile.allow_controlled_sources
    {
        return Err("expected USD reserve profile with no controlled sources".into());
    }
    if input.get("proof").is_none() {
        println!("{}", serde_json::to_string(&profile)?);
        return Ok(());
    }
    let proof: Vec<u8> = serde_json::from_value(input["proof"].clone())?;
    let public: Vec<u8> = serde_json::from_value(input["public"].clone())?;
    verify_bounded_sp1_groth16(
        &profile,
        NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1,
        &proof,
        &public,
    )
    .map_err(|e| e.code())?;
    let v = NavReservePublicValuesV1::decode(&public)?;
    let policy =
        NavOverlayPolicyV1::live_for_scale(v.valuation_scale).map_err(|_| "invalid scale")?;
    let overlay = nav_overlay_source_root_v2(&v.nav_asset_id, &v.valuation_unit_id, &[], &[])
        .map_err(|_| "invalid empty overlay")?;
    let (root, total) =
        nav_reserve_subscription_composite_source_root_v2(&v, &overlay, 0, &policy, 0)
            .map_err(|_| "invalid composite")?;
    let height = input["height"].as_u64().ok_or("missing height")?;
    if v.observation_not_before != v.observation_not_after
        || !height
            .checked_sub(v.observation_not_after)
            .is_some_and(|n| {
                (1..=postfiat_nav_reserve_protocol::MAX_SUBMISSION_LAG_BLOCKS).contains(&n)
            })
    {
        return Err("outside submission window".into());
    }
    let context = NavReserveVerifyContext {
        pftl_genesis_hash: input["genesis"].as_str().ok_or("missing genesis")?,
        nav_asset_id: input["asset"].as_str().ok_or("missing asset")?,
        proof_profile_id: &profile.profile_id,
        valuation_policy_hash: &profile.valuation_policy_hash,
        source_manifest_hash: &profile.source_manifest_hash,
        valuation_unit_id: &profile.valuation_unit_id,
        observation_epoch: input["epoch"].as_u64().ok_or("missing epoch")?,
        current_height: height,
        expected_proof_net_assets: total,
        packet_source_root: &root,
        packet_attestor_root: &v.valuation_trust_root,
        subscription_overlay_source_root: Some(&overlay),
        subscription_overlay_value: 0,
    };
    validate_nav_reserve_public_values_context_v2(&profile, &v, &context, unit, 0)
        .map_err(|e| e.code())?;
    println!(
        "{}",
        json!({"source_root":root,"attestor_root":v.valuation_trust_root,
        "verified_net_assets":total,"height":v.observation_not_after,"profile":profile.profile_id})
    );
    Ok(())
}
