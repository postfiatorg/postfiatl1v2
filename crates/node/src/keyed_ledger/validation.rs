//! Each caller owns a separate cache for one fixed predicate. Only a previous
//! successful call over the exact same immutable input can satisfy a check.
use postfiat_types::{
    keyed_ledger::{CollectionVersion, LedgerRecord},
    FastPayRecoveryCommitmentVersion, LedgerVec,
};
use std::{io, sync::Mutex};

pub(crate) type Encoding = Option<FastPayRecoveryCommitmentVersion>;
pub(crate) type CheckedRows = Mutex<Vec<(Encoding, CollectionVersion)>>;

pub(crate) fn check_rows<T: LedgerRecord>(
    cache: &CheckedRows,
    rows: &LedgerVec<T>,
    encoding: Encoding,
    mut check: impl FnMut(&T) -> io::Result<()>,
) -> io::Result<()> {
    let current = rows.version();
    let mut recent = cache.lock().unwrap();
    if recent
        .iter()
        .any(|(key, version)| *key == encoding && *version == current)
    {
        return Ok(());
    }
    if let Some(mut edits) = recent
        .iter()
        .rev()
        .filter(|(key, _)| *key == encoding)
        .find_map(|(_, version)| rows.edits_since(version))
    {
        edits.try_for_each(&mut check)?;
    } else {
        rows.iter().try_for_each(&mut check)?;
    }
    if recent.len() == 8 {
        recent.remove(0);
    }
    recent.push((encoding, current));
    Ok(())
}

#[derive(PartialEq, Eq)]
struct IssuedInputs {
    custody: [CollectionVersion; 11],
    orchard: Vec<(String, u64)>,
    pq: Vec<(String, u64)>,
}

pub(crate) fn check_issued_caps(
    ledger: &crate::LedgerState,
    shielded: &crate::ShieldedState,
) -> io::Result<()> {
    // These are all inputs to the activated issued-custody inventory, the
    // family caps, NAV cap, and public/Orchard/PQ sums. Keep the two shielded
    // domains separate: equal aggregate balances can have different validity.
    let inputs = IssuedInputs {
        custody: [
            ledger.asset_definitions.version(),
            ledger.nav_assets.version(),
            ledger.trustlines.version(),
            ledger.escrows.version(),
            ledger.offers.version(),
            ledger.owned_objects.version(),
            ledger.fast_lane_reserves.version(),
            ledger.asset_bridge_holds.version(),
            ledger.collected_private_fees.version(),
            ledger.pftl_uniswap_routes.version(),
            ledger.pftl_uniswap_source_custody.version(),
        ],
        orchard: shielded
            .asset_orchard_balances()
            .iter()
            .map(|b| (b.asset_id.clone(), b.live_total))
            .collect(),
        pq: shielded
            .pq_pool_v1
            .iter()
            .flat_map(|p| p.issued_assets())
            .map(|(id, state)| (id.to_owned(), state.reserve))
            .collect(),
    };
    static RECENT: Mutex<Vec<IssuedInputs>> = Mutex::new(Vec::new());
    let mut recent = RECENT.lock().unwrap();
    if recent.contains(&inputs) {
        return Ok(());
    }
    crate::state_commitment::verify_global_issued_asset_supply_caps(ledger, shielded)?;
    if recent.len() == 8 {
        recent.remove(0);
    }
    recent.push(inputs);
    Ok(())
}
