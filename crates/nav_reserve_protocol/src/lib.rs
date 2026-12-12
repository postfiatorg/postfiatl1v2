use postfiat_types::NavReservePublicValuesV1;
use sha3::{Digest, Sha3_384};

const PUBLIC_VALUES_HASH_DOMAIN_V1: &str = "postfiat.nav_reserve_public_values_hash.v1";
const SUBSCRIPTION_COMPOSITE_SOURCE_ROOT_DOMAIN_V1: &str =
    "postfiat.nav_reserve_subscription_composite_source_root.v1";

/// Derive the exact consensus source root and total assets for a reserve proof
/// plus a PFTL-accounted NAV-subscription overlay.
///
/// This host-side construction is shared by validator execution and the public
/// packet builder. It deliberately does not live in `postfiat-types`, which is
/// linked into the immutable SP1 guest and must not change merely because a
/// packet-construction helper changes.
pub fn nav_reserve_subscription_composite_source_root_v1(
    values: &NavReservePublicValuesV1,
    overlay_source_root: &str,
    overlay_value: u64,
) -> Result<(String, u64), String> {
    values.validate()?;
    validate_fixed_lower_hex("subscription_overlay_source_root", overlay_source_root, 48)?;
    if overlay_value == 0 {
        return Err("subscription overlay value must be nonzero".to_string());
    }
    let total = values
        .verified_net_assets
        .checked_add(overlay_value)
        .ok_or_else(|| "subscription overlay value overflows verified net assets".to_string())?;
    let encoded = values.encode()?;
    let public_values_hash = hash_hex_domain(PUBLIC_VALUES_HASH_DOMAIN_V1, &encoded);
    let preimage = format!(
        "asset_id={}\nprofile_id={}\nsource_manifest_hash={}\nproof_source_observation_root={}\npublic_values_hash={}\nproof_verified_net_assets={}\nsubscription_overlay_source_root={}\nsubscription_overlay_value={}\ntotal_verified_net_assets={}\n",
        values.nav_asset_id,
        values.proof_profile_id,
        values.source_manifest_hash,
        values.source_observation_root,
        public_values_hash,
        values.verified_net_assets,
        overlay_source_root,
        overlay_value,
        total,
    );
    Ok((
        hash_hex_domain(
            SUBSCRIPTION_COMPOSITE_SOURCE_ROOT_DOMAIN_V1,
            preimage.as_bytes(),
        ),
        total,
    ))
}

fn validate_fixed_lower_hex(field: &str, value: &str, bytes: usize) -> Result<(), String> {
    if value.len() != bytes.saturating_mul(2)
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(format!(
            "{field} must be exactly {bytes} bytes of lowercase hex"
        ));
    }
    Ok(())
}

fn hash_hex_domain(domain: &str, bytes: &[u8]) -> String {
    let mut hasher = Sha3_384::new();
    hasher.update(domain.as_bytes());
    hasher.update([0u8]);
    hasher.update(bytes);
    bytes_to_hex(&hasher.finalize())
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(bytes.len().saturating_mul(2));
    for byte in bytes {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_types::{NavReserveTrustCountsV1, NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1};

    fn fixture() -> NavReservePublicValuesV1 {
        NavReservePublicValuesV1 {
            schema: NAV_RESERVE_PUBLIC_VALUES_SCHEMA_V1.to_string(),
            pftl_genesis_hash: "01".repeat(48),
            nav_asset_id: "02".repeat(48),
            proof_profile_id: "03".repeat(48),
            valuation_policy_hash: "04".repeat(32),
            source_manifest_hash: "05".repeat(48),
            valuation_unit_id: "06".repeat(48),
            valuation_scale: 1_000_000,
            observation_epoch: 7,
            observation_not_before: 40,
            observation_not_after: 44,
            source_observation_root: "07".repeat(48),
            gross_assets: 1_200_000,
            total_liabilities: 200_000,
            verified_net_assets: 1_000_000,
            cryptographically_verified_value: 600_000,
            attested_value: 400_000,
            controlled_value: 0,
            source_count: 3,
            quantity_trust_counts: NavReserveTrustCountsV1 {
                cryptographic: 2,
                attested: 1,
                controlled: 0,
            },
            valuation_trust_counts: NavReserveTrustCountsV1 {
                cryptographic: 1,
                attested: 2,
                controlled: 0,
            },
            quantity_trust_root: "08".repeat(48),
            valuation_trust_root: "09".repeat(48),
            source_disclosure_root: "0a".repeat(48),
        }
    }

    #[test]
    fn subscription_composite_root_has_stable_vector_and_bounds() {
        let value = fixture();
        let overlay_root = "0b".repeat(48);
        let (root, total) =
            nav_reserve_subscription_composite_source_root_v1(&value, &overlay_root, 75)
                .expect("valid subscription overlay");
        assert_eq!(total, 1_000_075);
        assert_eq!(
            root,
            "de231528d015f5f4b7290b59837e343d13fc4b392dcd0beab8d87ba2959470c2173a413ae94b2c53dc2a16af21063ab4"
        );
        assert!(
            nav_reserve_subscription_composite_source_root_v1(&value, &overlay_root, 0,).is_err()
        );
        assert!(nav_reserve_subscription_composite_source_root_v1(&value, "0b", 75).is_err());

        let mut overflowing = value;
        overflowing.gross_assets = u64::MAX;
        overflowing.total_liabilities = 0;
        overflowing.verified_net_assets = u64::MAX;
        overflowing.cryptographically_verified_value = u64::MAX;
        overflowing.attested_value = 0;
        assert!(
            nav_reserve_subscription_composite_source_root_v1(&overflowing, &overlay_root, 1,)
                .is_err()
        );
    }
    use NavOverlayCompositeError::*;

    #[test]
    fn n01_canonical_policy_and_composite() {
        let v = fixture();
        let p = NavOverlayPolicyV1::live_for_scale(v.valuation_scale).unwrap();
        assert_eq!(hash_hex_domain(PUBLIC_VALUES_HASH_DOMAIN_V1,&v.encode().unwrap()),"2ad13ae26a86865412d7acceedc2c5a4522fb991d9e52a37b2051ea4523788a859ab4a58dd2361bfa89bafd2fd5292f3");
        let hash = nav_overlay_policy_hash_v1(&p, 44);
        assert_eq!(hash,"2cbc385dacee8ccb28623143f9273b754e66387875350f905b912f5302081b89bf53b19b2028cdad63ebbf0f4748d880");
        assert_eq!(p.payload(44).len(), 42);
        for i in 0..42 {
            let mut bytes = p.payload(44);
            bytes[i] ^= 1;
            assert_ne!(
                hash_hex_domain("postfiat.nav_overlay_policy.v1", &bytes),
                hash
            );
        }
        assert_eq!(nav_reserve_subscription_composite_source_root_v2(&v,&"0b".repeat(48),75,&p,0).unwrap(),("02954390462ecb7d793abfa1258ed98f75075d82e391dc291be1c84b1cad2ef216a2852835f7c315ea13af47baad3319".into(),1_000_075));
    }
    #[test]
    fn n04_n05_independent_caps() {
        let check = |scale, r, o, prev| {
            let mut v = fixture();
            v.valuation_scale = scale;
            v.total_liabilities = 0;
            v.gross_assets = r;
            v.verified_net_assets = r;
            v.cryptographically_verified_value = r;
            v.attested_value = 0;
            nav_reserve_subscription_composite_source_root_v2(
                &v,
                &"01".repeat(48),
                o,
                &NavOverlayPolicyV1::live_for_scale(scale).unwrap(),
                prev,
            )
            .map(|_| ())
        };
        assert_eq!(check(1, 100_000, 10_000, 0), Ok(()));
        assert_eq!(check(1, 100_000, 10_001, 0), Err(RatioExceeded));
        assert_eq!(check(1, 0, 1, 0), Err(ZeroBase));
        assert_eq!(check(1, u64::MAX, 1, 0), Err(Overflow));
        for (r, o, prev, err) in [
            (
                2_000_000_000_000,
                100_000_000_000,
                100_000_000_000,
                AbsoluteExceeded,
            ),
            (
                500_000_000_000,
                14_000_000_000,
                4_000_000_000,
                DeltaExceeded,
            ),
        ] {
            assert_eq!(check(1_000_000, r, o + 1, prev), Err(err));
            assert_eq!(check(1_000_000, r, o, prev), Ok(()));
        }
        assert_eq!(check(1_000_000, 500_000_000_000, 0, 14_000_000_000), Ok(()));
        assert_eq!(
            check(1_000_000, 500_000_000_000, 14_000_000_000, 0),
            Err(DeltaExceeded)
        );
    }
    #[test]
    fn n06_price_and_policy_bounds() {
        let mut p = NavOverlayPolicyV1::live_for_scale(1).unwrap();
        assert_eq!(p.max_overlay_bps, 1000);
        for b in [0, 1, 1000, 2500, 2501] {
            p.max_overlay_bps = b;
            assert_eq!(p.validate(1).is_ok(), (1..=2500).contains(&b));
        }
        for t in 1..=1000u64 {
            for s in 1..=128u64 {
                for u in [1, 100, 1_000_000u128] {
                    let px = u128::from(t) * u / u128::from(s);
                    let price = postfiat_types::nav_per_unit_floor_with_unit_scale(t, s, u);
                    if px == 0 {
                        assert!(price.is_err() || price == Ok(0));
                        continue;
                    }
                    assert_eq!(price, Ok(px as u64));
                    let claim = |p: u128| (u128::from(s) * p).div_ceil(u);
                    assert!(claim(px) <= u128::from(t) && claim(px + 1) > u128::from(t));
                }
            }
        }
    }
}

pub use postfiat_types::{NavOverlayAllocationRowV2, NavOverlayPrincipalRowV2};
pub const MAX_SUBMISSION_LAG_BLOCKS: u64 = 10;
pub const MAX_PRICE_USE_WINDOW: u64 = 100;
pub const MAX_OVERLAY_ROWS: usize = 1024;
pub const MIN_INTAKE_WHOLE_UNITS: u64 = 10;
pub const EPOCH_FLOW_CAP_WHOLE_UNITS: u64 = 10_000;
pub const LIVE_MAX_OVERLAY_BPS: u16 = 1_000;
pub const MAX_HELPER_OVERLAY_BPS: u16 = 2_500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavOverlayCompositeError {
    InvalidValues,
    InvalidRow,
    InvalidPolicy,
    ZeroBase,
    Overflow,
    RatioExceeded,
    AbsoluteExceeded,
    DeltaExceeded,
}
impl NavOverlayCompositeError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidValues => "sp1_public_values_decode_failed",
            Self::InvalidRow => "nav_overlay_row_invalid",
            Self::InvalidPolicy => "nav_overlay_policy_invalid",
            Self::ZeroBase => "nav_overlay_zero_base",
            Self::Overflow => "nav_subscription_overlay_overflow",
            Self::RatioExceeded => "nav_overlay_ratio_exceeded",
            Self::AbsoluteExceeded => "nav_overlay_absolute_exceeded",
            Self::DeltaExceeded => "nav_overlay_delta_exceeded",
        }
    }
}
type OverlayResult<T> = Result<T, NavOverlayCompositeError>;
use NavOverlayCompositeError::{InvalidPolicy, InvalidRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NavOverlayPolicyV1 {
    pub max_overlay_bps: u16,
    pub max_overlay_abs_units: u64,
    pub max_overlay_epoch_delta_units: u64,
    pub max_overlay_age_blocks: u64,
    pub bootstrap_max_overlay_units: u64,
}
impl NavOverlayPolicyV1 {
    pub fn live_for_scale(valuation_scale: u64) -> OverlayResult<Self> {
        if valuation_scale == 0 {
            return Err(InvalidPolicy);
        }
        Ok(Self {
            max_overlay_bps: LIVE_MAX_OVERLAY_BPS,
            max_overlay_abs_units: valuation_scale.checked_mul(100_000).ok_or(InvalidPolicy)?,
            max_overlay_epoch_delta_units: valuation_scale
                .checked_mul(EPOCH_FLOW_CAP_WHOLE_UNITS)
                .ok_or(InvalidPolicy)?,
            max_overlay_age_blocks: MAX_PRICE_USE_WINDOW,
            bootstrap_max_overlay_units: 0,
        })
    }
    pub fn validate(&self, valuation_scale: u64) -> OverlayResult<()> {
        let live = Self::live_for_scale(valuation_scale)?;
        if !(1..=MAX_HELPER_OVERLAY_BPS).contains(&self.max_overlay_bps)
            || !(1..=live.max_overlay_abs_units).contains(&self.max_overlay_abs_units)
            || !(1..=live
                .max_overlay_epoch_delta_units
                .min(self.max_overlay_abs_units))
                .contains(&self.max_overlay_epoch_delta_units)
            || !(1..=MAX_PRICE_USE_WINDOW).contains(&self.max_overlay_age_blocks)
            || self.bootstrap_max_overlay_units != 0
        {
            return Err(InvalidPolicy);
        }
        Ok(())
    }
    pub fn exposure_limit(&self, reserves: u64) -> u64 {
        ((u128::from(reserves) * u128::from(self.max_overlay_bps) / 10_000)
            .min(u128::from(self.max_overlay_abs_units))) as u64
    }
    fn payload(&self, cutoff: u64) -> Vec<u8> {
        let mut b = Vec::with_capacity(42);
        b.extend(self.max_overlay_bps.to_be_bytes());
        for v in [
            self.max_overlay_abs_units,
            self.max_overlay_epoch_delta_units,
            self.max_overlay_age_blocks,
            self.bootstrap_max_overlay_units,
            cutoff,
        ] {
            b.extend(v.to_be_bytes())
        }
        b
    }
}

fn decode<const N: usize>(s: &str) -> OverlayResult<[u8; N]> {
    validate_fixed_lower_hex("digest", s, N).map_err(|_| InvalidRow)?;
    let mut bytes = [0; N];
    for (i, out) in bytes.iter_mut().enumerate() {
        *out = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| InvalidRow)?;
    }
    Ok(bytes)
}
pub fn nav_overlay_policy_hash_v1(policy: &NavOverlayPolicyV1, cutoff_height: u64) -> String {
    hash_hex_domain(
        "postfiat.nav_overlay_policy.v1",
        &policy.payload(cutoff_height),
    )
}
pub fn nav_cutoff_snapshot_id_v1(
    packet_id: &str,
    base: u64,
    cutoff: u64,
    ancestor_ledger_root: &str,
    source_root: &str,
    supply: u64,
    price: u64,
) -> OverlayResult<String> {
    let mut b = Vec::with_capacity(176);
    b.extend(decode::<48>(packet_id)?);
    b.extend(base.to_be_bytes());
    b.extend(cutoff.to_be_bytes());
    b.extend(decode::<48>(ancestor_ledger_root)?);
    b.extend(decode::<48>(source_root)?);
    b.extend(supply.to_be_bytes());
    b.extend(price.to_be_bytes());
    Ok(hash_hex_domain("postfiat.nav_cutoff_snapshot.v1", &b))
}

pub fn nav_overlay_source_root_v2(
    nav_asset_id: &str,
    valuation_unit_id: &str,
    allocations: &[NavOverlayAllocationRowV2],
    principals: &[NavOverlayPrincipalRowV2],
) -> OverlayResult<String> {
    if allocations
        .len()
        .checked_add(principals.len())
        .ok_or(InvalidRow)?
        > MAX_OVERLAY_ROWS
    {
        return Err(InvalidRow);
    }
    let mut a: Vec<_> = allocations.iter().collect();
    let mut p: Vec<_> = principals.iter().collect();
    a.sort_unstable_by_key(|r| &r.allocation_id);
    p.sort_unstable_by_key(|r| (&r.route_id, &r.series_id, r.credit_height));
    if a.windows(2)
        .any(|r| r[0].allocation_id == r[1].allocation_id)
        || p.windows(2).any(|r| {
            r[0].route_id == r[1].route_id
                && r[0].series_id == r[1].series_id
                && r[0].credit_height == r[1].credit_height
        })
    {
        return Err(InvalidRow);
    }
    let mut h = Sha3_384::new();
    h.update(b"postfiat.nav_subscription_source_root.v2\0");
    h.update(decode::<48>(nav_asset_id)?);
    h.update(decode::<48>(valuation_unit_id)?);
    h.update((a.len() as u32).to_be_bytes());
    for r in a {
        if r.released_atoms >= r.amount_atoms || r.value_nav_units == 0 || r.retired_at_height == 0
        {
            return Err(InvalidRow);
        }
        for d in [&r.allocation_id, &r.asset_id, &r.bucket_id, &r.receipt_id] {
            h.update(decode::<48>(d)?)
        }
        for v in [
            r.amount_atoms,
            r.released_atoms,
            r.retired_at_height,
            r.value_nav_units,
        ] {
            h.update(v.to_be_bytes())
        }
    }
    h.update((p.len() as u32).to_be_bytes());
    for r in p {
        if !(1..=256).contains(&r.route_id.len())
            || r.remaining_atoms == 0
            || r.value_nav_units == 0
            || r.credit_height == 0
            || r.credit_height > r.last_principal_update_height
        {
            return Err(InvalidRow);
        }
        h.update((r.route_id.len() as u32).to_be_bytes());
        h.update(r.route_id.as_bytes());
        h.update(r.ethereum_chain_id.to_be_bytes());
        h.update(decode::<20>(
            r.handoff_controller
                .strip_prefix("0x")
                .unwrap_or(&r.handoff_controller),
        )?);
        for d in [&r.settlement_asset_id, &r.series_id, &r.bucket_id] {
            h.update(decode::<48>(d)?)
        }
        for v in [
            r.credit_height,
            r.last_principal_update_height,
            r.remaining_atoms,
            r.value_nav_units,
        ] {
            h.update(v.to_be_bytes())
        }
    }
    Ok(bytes_to_hex(&h.finalize()))
}

pub fn nav_reserve_subscription_composite_source_root_v2(
    values: &NavReservePublicValuesV1,
    overlay_source_root: &str,
    overlay_value: u64,
    policy: &NavOverlayPolicyV1,
    prev_overlay_value: u64,
) -> OverlayResult<(String, u64)> {
    use NavOverlayCompositeError::*;
    let encoded = values.encode().map_err(|_| InvalidValues)?;
    let overlay = decode::<48>(overlay_source_root)?;
    policy.validate(values.valuation_scale)?;
    let r = values.verified_net_assets;
    if r == 0 && overlay_value > 0 {
        return Err(ZeroBase);
    }
    let total = r.checked_add(overlay_value).ok_or(Overflow)?;
    if u128::from(overlay_value) > u128::from(r) * u128::from(policy.max_overlay_bps) / 10_000 {
        return Err(RatioExceeded);
    }
    if overlay_value > policy.max_overlay_abs_units {
        return Err(AbsoluteExceeded);
    }
    if overlay_value.saturating_sub(prev_overlay_value) > policy.max_overlay_epoch_delta_units {
        return Err(DeltaExceeded);
    }
    let mut b = Vec::with_capacity(216);
    b.extend(decode::<48>(&hash_hex_domain(
        PUBLIC_VALUES_HASH_DOMAIN_V1,
        &encoded,
    ))?);
    b.extend(decode::<48>(&values.source_observation_root)?);
    b.extend(r.to_be_bytes());
    b.extend(overlay);
    b.extend(overlay_value.to_be_bytes());
    b.extend(decode::<48>(&nav_overlay_policy_hash_v1(
        policy,
        values.observation_not_after,
    ))?);
    b.extend(total.to_be_bytes());
    debug_assert_eq!(b.len(), 216);
    Ok((
        hash_hex_domain(
            "postfiat.nav_reserve_subscription_composite_source_root.v2",
            &b,
        ),
        total,
    ))
}
