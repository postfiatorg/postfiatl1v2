//! Projection helpers for a new-chain ledger. The live node still uses its
//! configured historical commitment and transactional storage.
use postfiat_state_engine::{bare_root, Change, Hash};
use postfiat_types::{
    keyed_ledger::{entries, Changes},
    LedgerState,
};
use std::io;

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
