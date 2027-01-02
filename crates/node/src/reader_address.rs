//! Shared address parsing and normalization for read-only RPC and CLI queries.
//!
//! Ledger state stores canonical lowercase addresses (`pf` + 40 lowercase hex
//! for v1 ML-DSA-65 accounts and `pf` + 64 lowercase hex for v2 root
//! accounts). Wallets and backups display addresses in mixed-case checksum
//! form. Readers accept both the canonical lowercase form and the exact
//! checksummed form, normalize to lowercase for every lookup and cache key,
//! and refuse wrong checksums, uppercase `PF` prefixes, and malformed
//! address-shaped `pf...` inputs (including truncated all-lowercase hex
//! addresses) instead of returning an empty zero-balance account.
//!
//! General ledger and history readers (`normalize_reader_address`) preserve
//! `FEE_COLLECTOR_ADDRESS`, shielded pool IDs (`orchard-v1`,
//! `asset-orchard-v1`), and non-hex legacy identifiers that can legitimately
//! appear in historical blocks and `account_tx` shards. Private-pool readers
//! (`normalize_strict_reader_address`) require a canonical or checksummed
//! v1/v2 PFTL address.
//!
//! Signed transactions are intentionally untouched: transaction admission and
//! execution continue to enforce canonical lowercase addresses via
//! `postfiat_execution::recipient_format`.

use std::io;

use postfiat_crypto_provider::{
    checksum_address, is_canonical_address, parse_address, AddressError,
};
use postfiat_execution::FEE_COLLECTOR_ADDRESS;
use postfiat_types::root_accounts::RootAddress;
use postfiat_types::MAX_TEXT_FIELD_BYTES;

/// Stable RPC error code when a reader query carries a mixed-case (or
/// all-uppercase-hex) address after lowercase `pf` whose checksum does not
/// verify.
pub const INVALID_READER_ADDRESS_CHECKSUM_CODE: &str = "invalid_address_checksum";

/// Stable RPC error code when a reader query carries a malformed address
/// (missing/uppercase `pf` prefix, wrong length, non-hex characters,
/// whitespace, or non-ASCII characters).
pub const INVALID_READER_ADDRESS_CODE: &str = "invalid_address";

/// Stable RPC error code carried by a reader address validation error, if the
/// error message begins with one (either directly or immediately after the
/// `"rpc <method> failed: "` dispatch prefix).
pub fn reader_address_error_code(message: &str) -> Option<&'static str> {
    let tail = message
        .strip_prefix("rpc ")
        .and_then(|rest| rest.split_once(" failed: "))
        .map_or(message, |(_, rest)| rest);
    [
        INVALID_READER_ADDRESS_CHECKSUM_CODE,
        INVALID_READER_ADDRESS_CODE,
    ]
    .into_iter()
    .find(|code| tail.starts_with(&format!("{code}: ")))
}

fn invalid_reader_address(field: &str, detail: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{INVALID_READER_ADDRESS_CODE}: {field}: {detail}"),
    )
}

fn invalid_reader_checksum(field: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!(
            "{INVALID_READER_ADDRESS_CHECKSUM_CODE}: {field}: {}",
            AddressError::BadChecksum
        ),
    )
}

fn parse_v1_or_v2_address(field: &str, value: &str) -> io::Result<String> {
    if value.is_ascii() && value.len() == 66 && value.starts_with("pf") {
        let digits = &value[2..];
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(invalid_reader_address(
                field,
                "address must be `pf` followed by 40 or 64 hex characters (0-9, a-f)",
            ));
        }
        return match value.parse::<RootAddress>() {
            Ok(root) => Ok(root.to_string()),
            Err(_) if digits.bytes().any(|b| b.is_ascii_uppercase()) => {
                Err(invalid_reader_checksum(field))
            }
            Err(_) => Err(invalid_reader_address(
                field,
                "address must be `pf` followed by 40 or 64 hex characters (0-9, a-f)",
            )),
        };
    }
    match parse_address(value) {
        Ok(canonical) => Ok(canonical),
        Err(AddressError::BadChecksum) => Err(invalid_reader_checksum(field)),
        Err(error) => Err(invalid_reader_address(field, error)),
    }
}

/// Validates and normalizes an account address passed to a general read-only
/// query (`account`, `account_tx`, assets, escrows, offers, NFTs, bridge holds,
/// and read-only fee quotes).
///
/// - `FEE_COLLECTOR_ADDRESS` is accepted as-is.
/// - Canonical lowercase v1 (`pf` + 40 hex) and v2 (`pf` + 64 hex) addresses
///   are accepted as-is.
/// - Exact checksummed v1 and v2 addresses are verified and normalized to
///   canonical lowercase.
/// - Wrong checksums on v1 or v2 addresses (including all-uppercase hex after
///   lowercase `pf`) are refused with [`INVALID_READER_ADDRESS_CHECKSUM_CODE`].
/// - Uppercase `PF`/`Pf`/`pF` prefixes, wrong-length hex `pf...` inputs (such
///   as a truncated lowercase or mixed-case address), mixed-case non-hex
///   `pf...` inputs, empty/whitespace/control, or non-ASCII strings are refused
///   with [`INVALID_READER_ADDRESS_CODE`].
/// - Shielded pool IDs (`orchard-v1`, `asset-orchard-v1`) and non-hex
///   all-lowercase legacy identifiers pass through unchanged.
pub fn normalize_reader_address(field: &str, value: &str) -> io::Result<String> {
    if value == FEE_COLLECTOR_ADDRESS {
        return Ok(value.to_string());
    }
    if value.trim().is_empty() {
        return Err(invalid_reader_address(field, "address must be nonempty"));
    }
    if value != value.trim() || value.chars().any(char::is_control) {
        return Err(invalid_reader_address(
            field,
            "address must not contain leading, trailing, or control whitespace",
        ));
    }
    if !value.is_ascii() {
        return Err(invalid_reader_address(
            field,
            "address must contain only ASCII characters",
        ));
    }
    if value.len() > MAX_TEXT_FIELD_BYTES {
        return Err(invalid_reader_address(
            field,
            format!("address exceeds {MAX_TEXT_FIELD_BYTES} bytes"),
        ));
    }

    let bytes = value.as_bytes();
    if let [first, second, rest @ ..] = bytes {
        if first.eq_ignore_ascii_case(&b'p') && second.eq_ignore_ascii_case(&b'f') {
            if *first != b'p' || *second != b'f' {
                return Err(invalid_reader_address(field, AddressError::UppercasePrefix));
            }
            if rest.iter().all(u8::is_ascii_hexdigit) || rest.iter().any(u8::is_ascii_uppercase) {
                return parse_v1_or_v2_address(field, value);
            }
        }
    }
    Ok(value.to_string())
}

/// Validates and normalizes an optional account address filter in a general
/// read-only query.
pub fn normalize_optional_reader_address(
    field: &str,
    value: Option<String>,
) -> io::Result<Option<String>> {
    value
        .map(|address| normalize_reader_address(field, &address))
        .transpose()
}

/// Strictly validates and normalizes a v1 or v2 PFTL account address for
/// readers that require a canonical or checksummed PFTL address (such as
/// private-pool reads).
pub fn normalize_strict_reader_address(field: &str, value: &str) -> io::Result<String> {
    parse_v1_or_v2_address(field, value)
}

/// Strictly validates and normalizes an optional v1 or v2 PFTL account address.
pub fn normalize_optional_strict_reader_address(
    field: &str,
    value: Option<String>,
) -> io::Result<Option<String>> {
    value
        .map(|address| normalize_strict_reader_address(field, &address))
        .transpose()
}

/// Returns the checksummed display form for a canonical lowercase v1 or v2
/// address, or `None` for non-canonical/special addresses (such as the fee
/// collector sink).
pub fn checksummed_display_address(canonical: &str) -> Option<String> {
    if is_canonical_address(canonical) {
        return checksum_address(canonical).ok();
    }
    if RootAddress::is_canonical(canonical) {
        return canonical
            .parse::<RootAddress>()
            .ok()
            .map(RootAddress::checksummed);
    }
    None
}
