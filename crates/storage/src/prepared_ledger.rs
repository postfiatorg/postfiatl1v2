use super::*;
use serde_json::value::RawValue;

/// The decoded value and its exact compact encoding cannot be constructed or
/// mutated independently. Storage checks the value before reusing the bytes.
pub struct PreparedLedger {
    ledger: LedgerState,
    json: Arc<RawValue>,
}

impl PreparedLedger {
    pub fn new(ledger: &LedgerState) -> io::Result<Self> {
        Self::with_limit(ledger, MAX_STATE_FILE_BYTES)
    }

    fn with_limit(ledger: &LedgerState, limit: u64) -> io::Result<Self> {
        // Count the exact legacy pretty representation, including its MAC
        // trailer, before allocating the compact JSON or cloning the ledger.
        let mut size = SerializedSizeCounter::default();
        serde_json::to_writer_pretty(&mut size, ledger).map_err(invalid_data)?;
        validate_state_file_lengths("replicated ledger state", size.bytes, size.bytes, limit)?;
        #[cfg(feature = "block-work-counts")]
        crate::transactional::block_work_counts::ledger_encoded();
        let json = serde_json::value::to_raw_value(ledger).map_err(invalid_data)?;
        Ok(Self {
            ledger: ledger.clone(),
            json: Arc::from(json),
        })
    }

    pub fn ledger(&self) -> &LedgerState {
        &self.ledger
    }
    pub fn encoding_for(&self, ledger: &LedgerState) -> Option<Arc<RawValue>> {
        (&self.ledger == ledger).then(|| Arc::clone(&self.json))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pretty_limit_with_trailer_precedes_compact_encoding() {
        let ledger = LedgerState::empty();
        let limit = serde_json::to_vec_pretty(&ledger).unwrap().len() as u64
            + FILE_MAC_MARKER.len() as u64
            + 2 * MAC_BYTES as u64
            + 2;
        #[cfg(feature = "block-work-counts")]
        crate::transactional::block_work_counts::take();
        assert!(PreparedLedger::with_limit(&ledger, limit - 1).is_err());
        #[cfg(feature = "block-work-counts")]
        assert_eq!(crate::transactional::block_work_counts::take().encodes, 0);
        let prepared = PreparedLedger::with_limit(&ledger, limit).unwrap();
        assert_eq!(
            prepared.encoding_for(&ledger).unwrap().get().as_bytes(),
            serde_json::to_vec(&ledger).unwrap()
        );
    }
}
