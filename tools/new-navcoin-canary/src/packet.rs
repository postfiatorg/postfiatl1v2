use anyhow::{ensure, Result};
use postfiat_execution::{
    derive_nav_reserve_subscription_composite_source_root_v1, NavSubscriptionReserveOverlay,
};
use postfiat_types::NavReservePublicValuesV1;

pub fn compose(
    values: &NavReservePublicValuesV1,
    overlay: Option<&NavSubscriptionReserveOverlay>,
    supply: u64,
) -> Result<serde_json::Value> {
    values.validate().map_err(anyhow::Error::msg)?;
    ensure!(supply > 0, "zero circulating supply");
    let (root, total) = match overlay {
        Some(o) => derive_nav_reserve_subscription_composite_source_root_v1(
            values,
            &o.source_root,
            o.value_nav_units,
        )
        .map_err(anyhow::Error::msg)?,
        None => (
            values.source_observation_root.clone(),
            values.verified_net_assets,
        ),
    };
    let price =
        u64::try_from(u128::from(total) * u128::from(values.valuation_scale) / u128::from(supply))?;
    Ok(
        serde_json::json!({"source_root":root,"verified_net_assets":total,
        "proof_verified_net_assets":values.verified_net_assets,"attested_value":values.attested_value,
        "overlay_value":overlay.map_or(0,|o|o.value_nav_units),"overlay_source_root":overlay.map(|o|&o.source_root),
        "supply_atoms":supply,"nav_per_unit":price}),
    )
}
