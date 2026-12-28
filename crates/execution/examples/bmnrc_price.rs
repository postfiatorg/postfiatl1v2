// Offline publisher. Reuse the exact parent projection and V2 root codec.
use postfiat_execution::*;
use postfiat_types::*;
use serde_json::{json, Value};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let [state, proof, public] = std::env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "expected state.json proof-calldata.bin public-values.bin")?;
    let mut input: Value = serde_json::from_slice(&std::fs::read(state)?)?;
    let l: LedgerState = serde_json::from_value(input["ledger"].take())?;
    let h = input["height"]
        .as_u64()
        .ok_or("missing height")?
        .checked_add(1)
        .ok_or("height overflow")?;
    let public = std::fs::read(public)?;
    let proof = std::fs::read(proof)?;
    let v = NavReservePublicValuesV1::decode(&public)?;
    if v.pftl_genesis_hash != solana_exit::TESTNET_GENESIS || v.valuation_scale != 1_000_000 ||
        v.nav_asset_id != "a06661c7f8d40f69513fef41e38ead219dfe0cb586ecb45ae6b894859365f8e580c9b997075817742f128052f3ae41d6" {
        return Err("wrong BMNRC domain".into());
    }
    let nav = l.nav_asset(&v.nav_asset_id).ok_or("missing asset")?;
    let profile = l
        .nav_proof_profiles
        .iter()
        .find(|p| p.profile_id == nav.proof_profile)
        .ok_or("missing profile")?;
    let s = nav_subscription_reserve_overlay_v2(&l, &v, 1, h).map_err(|e| e.1)?;
    let supply = issued_asset_supply(&l, &nav.asset_id).map_err(|e| e.1)?;
    let route = l
        .pftl_uniswap_routes
        .iter()
        .find(|r| r.native_only() && r.native_nav_asset_id == nav.asset_id);
    let retired = route.and_then(|r| r.v2.as_ref()?.locked_owner_atoms) == Some(0);
    if nav.halted
        || supply != nav.circulating_supply
        || s.cutoff_issued_inventory != supply
        || l.nav_reserve_packets
            .iter()
            // A pending holder packet can never finalize after retirement.
            .any(|p| {
                p.asset_id == nav.asset_id
                    && p.epoch >= v.observation_epoch
                    && !(retired && p.circulating_supply > 0)
            })
    {
        return Err("halted, supply changed or pending publication".into());
    }
    let price = if supply == 0 && s.overlay_value == 0 {
        v.valuation_scale
    } else {
        let r = route.ok_or("missing native route")?;
        if !r.paused
            || r.v2.as_ref().is_none_or(|x| {
                !x.active_reservations.is_empty() || x.locked_owner_atoms.unwrap_or(0) == 0
            })
            || !native_portfolio_in_band(r, v.verified_net_assets)
            || s.overlay_value != r.settlement_reserve_atoms
        {
            return Err(
                "stop publication: portfolio below opening floor, open intake, hold or cash mismatch".into(),
            );
        }
        nav_per_unit_floor_with_unit_scale(s.total_assets, supply, 1_000_000)?
    };
    verify_bounded_sp1_groth16(
        profile,
        NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1,
        &proof,
        &public,
    )
    .map_err(|e| e.code())?;
    validate_nav_reserve_public_values_context_v2(
        profile,
        &v,
        &NavReserveVerifyContext {
            pftl_genesis_hash: solana_exit::TESTNET_GENESIS,
            nav_asset_id: &nav.asset_id,
            proof_profile_id: &profile.profile_id,
            valuation_policy_hash: &profile.valuation_policy_hash,
            source_manifest_hash: &profile.source_manifest_hash,
            valuation_unit_id: &profile.valuation_unit_id,
            observation_epoch: v.observation_epoch,
            current_height: h,
            expected_proof_net_assets: v.verified_net_assets,
            packet_source_root: &s.composite_source_root,
            packet_attestor_root: &v.valuation_trust_root,
            subscription_overlay_source_root: Some(&s.overlay_source_root),
            subscription_overlay_value: s.overlay_value,
        },
        &nav.valuation_unit,
        s.previous_overlay_value,
    )
    .map_err(|e| e.code())?;
    let packet = postfiat_crypto_provider::hash_hex(
        "postfiat.nav.issuer.v1",
        &[public.as_slice(), proof.as_slice()].concat(),
    );
    println!(
        "{}",
        json!({
            "operation": "nav_reserve_submit", "issuer": nav.issuer, "submitter": nav.issuer,
            "asset_id": nav.asset_id, "epoch": v.observation_epoch, "proof_profile": profile.profile_id,
            "verified_net_assets": s.total_assets, "nav_per_unit": price, "circulating_supply": supply,
            "source_root": s.composite_source_root, "attestor_root": v.valuation_trust_root,
            "reserve_packet_hash": packet, "reserve_accounts": [],
            "sp1_public_values": public, "sp1_proof_bytes": proof
        })
    );
    Ok(())
}
