//! Projection helpers for a new-chain ledger. The live node still uses its
//! configured historical commitment and transactional storage.
use postfiat_state_engine::{bare_root, Change, Hash, View};
use postfiat_types::{
    keyed_ledger::{entries, Changes, Mirror, Rows},
    LedgerState,
};
use std::io;

/// Reconstruct the typed ledger from one pinned, authenticated engine view.
/// Raw identities and explicit order links reconstruct the execution collections.
pub fn restore_ledger(view: &View) -> io::Result<(LedgerState, Mirror)> {
    let mut rows = Rows::new();
    view.visit(|k, v| {
        rows.insert(k.to_vec(), v.to_vec());
        Ok(())
    })?;
    Mirror::from_rows(rows)
}

/// Rebuild pending FastPay state from a pinned block parent after a cache miss.
/// The caller supplies the verified pending fences selected for this parent and
/// the parent shielded state and its fee activation for the supply check.
pub fn restore_fastpay_candidate(
    view: &View,
    shielded: &crate::ShieldedState,
    effects: &[postfiat_types::FastPayVersionFenceV1],
    fee_activation: Option<u64>,
) -> io::Result<(LedgerState, Mirror)> {
    let (mut ledger, mirror) = restore_ledger(view)?;
    crate::block_replay_wallet::replay_confirmed_fastpay_fences_dependency_ordered(
        &mut ledger,
        shielded,
        effects,
        fee_activation,
    )?;
    Ok((ledger, mirror))
}

/// Independent full SBK1 fold for genesis and verification.
pub fn full_root(ledger: &LedgerState) -> io::Result<Hash> {
    bare_root(entries(ledger)?)
}

/// Preserve the canonical raw-key order of the projected net writes.
pub fn engine_changes(changes: Changes) -> Vec<Change> {
    changes
        .into_iter()
        .map(|(key, value)| match value {
            Some(bytes) => Change::Put(key, bytes),
            None => Change::Delete(key),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_sbk1_root_for_utf8_fee_and_activation_height() {
        let mut ledger = LedgerState::empty();
        ledger.collected_private_fees.insert("é".into(), 7);
        ledger.fastswap_activation_height = Some(9);
        let rows = entries(&ledger).unwrap();
        assert_eq!(
            rows.into_iter().collect::<Vec<_>>(),
            [(vec![25, 0xc3, 0xa9], vec![b'7']), (vec![41], vec![b'9'])]
        );
        // Independently folded using SHA3-384 and the SBK1 tags.
        let expected = postfiat_crypto_provider::hex_to_bytes(
            "2683d6e7d8cfbe9e5014efc628b3853d268eeaa976d3f9390835786021b2c895e5d8fb845a72abbac115e73a3de3822c",
        )
        .unwrap();
        assert_eq!(full_root(&ledger).unwrap().as_slice(), expected);
    }
}

#[cfg(test)]
mod engine_reload_tests;
