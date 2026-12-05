//! The proposal bounds pretty JSON, while redb and the FastPay sidecar
//! store compact JSON. Produce both lengths in one serde traversal.
use super::*;
use serde_json::ser::{Formatter, PrettyFormatter};
use serde_json::value::RawValue;

/// The decoded value and its exact compact encoding cannot be constructed or
/// mutated independently. Storage checks the value before reusing the bytes.
pub struct PreparedLedger {
    ledger: LedgerState,
    json: Arc<RawValue>,
}

impl PreparedLedger {
    pub fn new(ledger: &LedgerState) -> io::Result<Self> {
        #[cfg(feature = "block-work-counts")]
        crate::transactional::block_work_counts::ledger_encoded();
        let (json, pretty_len) = encode(ledger)?;
        validate_state_file_lengths(
            "replicated ledger state",
            pretty_len,
            pretty_len,
            MAX_STATE_FILE_BYTES,
        )?;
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

fn encode(value: &impl Serialize) -> io::Result<(Box<RawValue>, u64)> {
    let mut compact = Vec::new();
    let mut spaces = 0;
    let formatter = CountLayout {
        pretty: PrettyFormatter::new(),
        spaces: &mut spaces,
    };
    value
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut compact,
            formatter,
        ))
        .map_err(invalid_data)?;
    let pretty_len = compact.len() as u64 + spaces;
    let json = String::from_utf8(compact).map_err(invalid_data)?;
    // SAFETY: serde_json emitted a single JSON value. Only whitespace in
    // its structural formatter was removed; string contents bypass it.
    let raw = unsafe { RawValue::from_string_unchecked(json) };
    Ok((raw, pretty_len))
}

struct CountLayout<'a> {
    pretty: PrettyFormatter<'static>,
    spaces: &'a mut u64,
}

// Only structural tokens pass through this writer. Scalar and escaped
// string contents go straight to the ordinary serde_json writer.
struct LayoutWriter<'a, W: ?Sized> {
    compact: &'a mut W,
    spaces: &'a mut u64,
}
impl<W: ?Sized + Write> Write for LayoutWriter<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        for &byte in buf {
            if byte.is_ascii_whitespace() {
                *self.spaces += 1;
            } else {
                self.compact.write_all(&[byte])?;
            }
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        self.compact.flush()
    }
}

macro_rules! layout {
    ($method:ident $(, $first:ident)?) => {
        fn $method<W: ?Sized + Write>(&mut self, writer: &mut W $(, $first: bool)?) -> io::Result<()> {
            self.pretty.$method(&mut LayoutWriter { compact: writer, spaces: self.spaces } $(, $first)?)
        }
    };
}
impl Formatter for CountLayout<'_> {
    layout!(begin_array);
    layout!(end_array);
    layout!(begin_array_value, first);
    layout!(end_array_value);
    layout!(begin_object);
    layout!(end_object);
    layout!(begin_object_key, first);
    layout!(begin_object_value);
    layout!(end_object_value);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_bytes_and_pretty_lengths_match_the_store_serializers() {
        for value in [
            serde_json::json!({}),
            serde_json::json!([]),
            serde_json::json!([{"  ": [[], {}, "  ", "a\"b", "a\nb", "é", 12, true, null]}, [[]]]),
        ] {
            let (compact, pretty_len) = encode(&value).unwrap();
            assert_eq!(
                compact.get().as_bytes(),
                serde_json::to_vec(&value).unwrap()
            );
            assert_eq!(
                pretty_len,
                serde_json::to_vec_pretty(&value).unwrap().len() as u64
            );
        }
    }
}
