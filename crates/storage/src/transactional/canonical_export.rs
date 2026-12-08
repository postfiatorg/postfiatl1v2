use super::*;
use sha3::{Digest, Sha3_384};
use std::io::{BufRead, Read, Seek, SeekFrom, Write};

const CANONICAL_EXPORT_RECORD_SCHEMA: &str = "postfiat-transactional-canonical-export-record-v1";
const CANONICAL_EXPORT_FOOTER_SCHEMA: &str = "postfiat-transactional-canonical-export-footer-v1";
const CANONICAL_EXPORT_RECEIPT_SCHEMA: &str = "postfiat-transactional-canonical-export-receipt-v1";
const CANONICAL_EXPORT_HASH_DOMAIN: &[u8] = b"postfiat.transactional.canonical-export.records.v1";
/// The export holds every retained block (a legacy block log is bounded by
/// `MAX_BLOCK_LOG_FILE_BYTES`), its receipts and batch archive, and the current
/// state, with each record's JSON escaped again as a string. Twice the block log
/// bound covers that. The export is streamed to and from its file, so this
/// bounds disk use and verification time, not memory. It was 512 MiB until
/// devnet-2's export passed that near height 2059 and its snapshot could no
/// longer be imported.
const MAX_CANONICAL_EXPORT_BYTES: u64 = 2 * crate::MAX_BLOCK_LOG_FILE_BYTES;
/// One record line: a current-state value of at most `MAX_CURRENT_STATE_BYTES`,
/// at most doubled by escaping, plus its table, key and schema.
const MAX_CANONICAL_EXPORT_LINE_BYTES: u64 = 2 * MAX_CURRENT_STATE_BYTES as u64 + 1024 * 1024;
/// The footer is read from the file's tail; the writer emits a footer under 1 KiB.
const CANONICAL_EXPORT_TAIL_BYTES: u64 = 64 * 1024;
const MAX_CANONICAL_EXPORT_RECORDS: usize = 10_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanonicalExportReceiptV1 {
    pub schema: String,
    pub finalized_height: u64,
    pub record_count: u64,
    pub records_sha3_384: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CanonicalExportRecordV1 {
    schema: String,
    table: String,
    key: String,
    canonical_json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CanonicalExportFooterV1 {
    schema: String,
    finalized_height: u64,
    record_count: u64,
    records_sha3_384: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CanonicalCurrentStateEntry {
    domain: String,
    canonical_json: String,
}

fn export_error(code: StorageErrorCode, reason: &str, detail: impl fmt::Display) -> StorageError {
    StorageError::new(code, format!("{reason}: {detail}"))
}

fn canonical_json<T: Serialize + ?Sized>(value: &T) -> StorageResult<String> {
    serde_json::to_string(value).map_err(serialization_error)
}

fn export_record(
    table: &str,
    key: impl Into<String>,
    canonical_json: String,
) -> CanonicalExportRecordV1 {
    CanonicalExportRecordV1 {
        schema: CANONICAL_EXPORT_RECORD_SCHEMA.to_owned(),
        table: table.to_owned(),
        key: key.into(),
        canonical_json,
    }
}

fn canonical_export_hasher() -> Sha3_384 {
    let mut hasher = Sha3_384::new();
    hasher.update(CANONICAL_EXPORT_HASH_DOMAIN);
    hasher.update([0_u8]);
    hasher
}

fn add_export_bytes(written: u64, more: usize, what: &str) -> StorageResult<u64> {
    let total = written.checked_add(more as u64).ok_or_else(|| {
        StorageError::new(
            StorageErrorCode::SizeLimit,
            format!("{what} byte count overflow"),
        )
    })?;
    if total > MAX_CANONICAL_EXPORT_BYTES {
        return Err(StorageError::new(
            StorageErrorCode::SizeLimit,
            format!("{what} exceeds its closed byte bound"),
        ));
    }
    Ok(total)
}

fn export_write_error(error: io::Error) -> StorageError {
    export_error(
        StorageErrorCode::Database,
        "storage_canonical_export_write_failed",
        error,
    )
}

impl TransactionalStore {
    fn canonical_current_state_entries(&self) -> StorageResult<Vec<CanonicalCurrentStateEntry>> {
        self.counters
            .read_transactions
            .fetch_add(1, Ordering::Relaxed);
        let transaction = self.published_read()?;
        let table = transaction
            .open_table(CURRENT_STATE)
            .map_err(database_error)?;
        let capacity = usize::try_from(table.len().map_err(database_error)?).map_err(|_| {
            StorageError::new(
                StorageErrorCode::SizeLimit,
                "current-state export is too large",
            )
        })?;
        let mut entries = Vec::with_capacity(capacity);
        let mut byte_count = 0_u64;
        for entry in table.iter().map_err(database_error)? {
            let (key, value) = entry.map_err(database_error)?;
            let domain = std::str::from_utf8(key.value())
                .map_err(|_| {
                    StorageError::new(
                        StorageErrorCode::CorruptRecord,
                        "current-state export key is not UTF-8",
                    )
                })?
                .to_owned();
            validate_state_domain(&domain, false)?;
            let canonical = decode_authenticated_value(
                CURRENT_STATE_TABLE,
                key.value(),
                value.value(),
                MAX_CURRENT_STATE_BYTES,
                &self.integrity_key,
            )?;
            serde_json::from_slice::<serde_json::Value>(&canonical).map_err(serialization_error)?;
            let canonical_json = String::from_utf8(canonical).map_err(|_| {
                StorageError::new(
                    StorageErrorCode::CorruptRecord,
                    "current-state export value is not UTF-8 JSON",
                )
            })?;
            byte_count = byte_count
                .checked_add(domain.len() as u64)
                .and_then(|total| total.checked_add(canonical_json.len() as u64))
                .ok_or_else(|| {
                    StorageError::new(
                        StorageErrorCode::SizeLimit,
                        "current-state export byte count overflow",
                    )
                })?;
            entries.push(CanonicalCurrentStateEntry {
                domain,
                canonical_json,
            });
        }
        self.counters
            .full_history_scans
            .fetch_add(1, Ordering::Relaxed);
        self.counters
            .full_history_records_read
            .fetch_add(entries.len() as u64, Ordering::Relaxed);
        self.counters
            .full_history_bytes_read
            .fetch_add(byte_count, Ordering::Relaxed);
        Ok(entries)
    }

    fn canonical_export_records(
        &self,
    ) -> StorageResult<(Vec<CanonicalExportRecordV1>, TransactionalStoreMetaV1)> {
        self.verify_logical_integrity()?;
        let meta = self.meta()?;
        let blocks = self.blocks_in_height_order()?;
        let mut records = Vec::new();
        records.push(export_record(
            META_TABLE,
            "store-meta-v1",
            canonical_json(&meta)?,
        ));

        for block in &blocks {
            let height_key = format!("{:016x}", block.header.height);
            records.push(export_record(
                BLOCKS_BY_HEIGHT_TABLE,
                height_key,
                canonical_json(block)?,
            ));
            records.push(export_record(
                BLOCK_HEIGHT_BY_HASH_TABLE,
                block.header.block_hash.clone(),
                canonical_json(&block.header.height)?,
            ));
            for (position, receipt_id) in block.receipt_ids.iter().enumerate() {
                let receipt = self
                    .receipt_at_height(receipt_id, block.header.height)?
                    .ok_or_else(|| {
                        StorageError::new(
                            StorageErrorCode::CorruptRecord,
                            format!(
                                "canonical export receipt `{receipt_id}` at height {} is missing",
                                block.header.height
                            ),
                        )
                    })?;
                records.push(export_record(
                    RECEIPTS_BY_ID_TABLE,
                    canonical_json(&(receipt_id, block.header.height, position))?,
                    canonical_json(&receipt)?,
                ));
            }
            let archive = self
                .archived_batch(&block.header.batch_kind, &block.header.batch_id)?
                .ok_or_else(|| {
                    StorageError::new(
                        StorageErrorCode::CorruptRecord,
                        format!(
                            "canonical export archive for block {} is missing",
                            block.header.height
                        ),
                    )
                })?;
            records.push(export_record(
                BATCH_ARCHIVE_TABLE,
                canonical_json(&(&block.header.batch_kind, &block.header.batch_id))?,
                canonical_json(&archive)?,
            ));
        }

        for ordinal in 1..=meta.ordered_batch_count {
            let batch_id = self.ordered_batch_by_ordinal(ordinal)?.ok_or_else(|| {
                StorageError::new(
                    StorageErrorCode::CorruptRecord,
                    format!("canonical export ordered ordinal {ordinal} is missing"),
                )
            })?;
            records.push(export_record(
                ORDERED_BY_ORDINAL_TABLE,
                format!("{ordinal:016x}"),
                canonical_json(&batch_id)?,
            ));
        }
        for entry in self.canonical_current_state_entries()? {
            records.push(export_record(
                CURRENT_STATE_TABLE,
                entry.domain,
                entry.canonical_json,
            ));
        }
        for entry in self.canonical_history_index_entries()? {
            records.push(export_record(
                HISTORY_INDEXES_TABLE,
                entry.key_hex,
                entry.canonical_json,
            ));
        }

        records.sort_by(|left, right| (&left.table, &left.key).cmp(&(&right.table, &right.key)));
        if records
            .windows(2)
            .any(|pair| pair[0].table == pair[1].table && pair[0].key == pair[1].key)
        {
            return Err(StorageError::new(
                StorageErrorCode::CorruptRecord,
                "canonical export contains a duplicate table/key record",
            ));
        }
        if records.len() > MAX_CANONICAL_EXPORT_RECORDS {
            return Err(StorageError::new(
                StorageErrorCode::SizeLimit,
                "canonical export record count exceeds its closed bound",
            ));
        }
        Ok((records, meta))
    }

    /// Serialize the sorted records, one JSON line each, then the footer, into
    /// `out`. Each record is freed once written, so memory holds the records
    /// and one line, never the whole export. The bytes and the records root are
    /// those of the in-memory renderer this replaced.
    fn stream_canonical_jsonl_export(
        records: Vec<CanonicalExportRecordV1>,
        meta: &TransactionalStoreMetaV1,
        out: &mut impl Write,
    ) -> StorageResult<CanonicalExportReceiptV1> {
        let record_count = records.len() as u64;
        let mut hasher = canonical_export_hasher();
        let mut written = 0_u64;
        for record in records {
            let mut encoded = serde_json::to_vec(&record).map_err(serialization_error)?;
            drop(record);
            encoded.push(b'\n');
            written = add_export_bytes(written, encoded.len(), "canonical export")?;
            hasher.update(&encoded);
            out.write_all(&encoded).map_err(export_write_error)?;
        }
        let root = crate::integrity::to_hex(&hasher.finalize());
        let footer = CanonicalExportFooterV1 {
            schema: CANONICAL_EXPORT_FOOTER_SCHEMA.to_owned(),
            finalized_height: meta.finalized_height,
            record_count,
            records_sha3_384: root.clone(),
        };
        let mut encoded = serde_json::to_vec(&footer).map_err(serialization_error)?;
        encoded.push(b'\n');
        add_export_bytes(written, encoded.len(), "canonical export footer")?;
        out.write_all(&encoded).map_err(export_write_error)?;
        Ok(CanonicalExportReceiptV1 {
            schema: CANONICAL_EXPORT_RECEIPT_SCHEMA.to_owned(),
            finalized_height: meta.finalized_height,
            record_count,
            records_sha3_384: root,
        })
    }

    /// Write a deterministic JSONL audit export after a complete authenticated
    /// logical scan. This is never used by proposal, vote, or finalized commit.
    pub fn write_canonical_jsonl_export(
        &self,
        output: impl AsRef<Path>,
    ) -> StorageResult<CanonicalExportReceiptV1> {
        let output = output.as_ref();
        let (records, meta) = self.canonical_export_records()?;
        let mut render_error = None;
        let expected = crate::atomic_write_streamed_checked(
            output,
            |file| {
                let mut writer = io::BufWriter::with_capacity(1 << 20, file);
                let receipt = Self::stream_canonical_jsonl_export(records, &meta, &mut writer)
                    .map_err(|error| {
                        let failure = io::Error::other(error.to_string());
                        render_error = Some(error);
                        failure
                    })?;
                writer.flush()?;
                Ok(receipt)
            },
            |temporary| {
                verify_canonical_export_file(temporary)
                    .map(|_| ())
                    .map_err(io::Error::from)
            },
        )
        .map_err(|error| {
            render_error
                .take()
                .unwrap_or_else(|| export_write_error(error))
        })?;
        let observed = verify_canonical_export_file(output)?;
        if observed != expected {
            return Err(export_error(
                StorageErrorCode::IntegrityFailure,
                "storage_canonical_export_integrity_failure",
                "written export receipt differs from the authenticated source",
            ));
        }
        Ok(observed)
    }

    /// Verify a JSONL export and require it to be the exact deterministic
    /// export of this authenticated logical store.
    pub fn verify_canonical_jsonl_export(
        &self,
        input: impl AsRef<Path>,
    ) -> StorageResult<CanonicalExportReceiptV1> {
        let observed = verify_canonical_export_file(input.as_ref())?;
        let (records, meta) = self.canonical_export_records()?;
        let expected = Self::stream_canonical_jsonl_export(records, &meta, &mut io::sink())?;
        if observed != expected {
            return Err(export_error(
                StorageErrorCode::IntegrityFailure,
                "storage_canonical_export_substituted",
                "export root, count, or finalized height differs from the authenticated store",
            ));
        }
        Ok(observed)
    }
}

fn export_read_error(error: io::Error) -> StorageError {
    let reason = if error.kind() == io::ErrorKind::NotFound {
        "storage_canonical_export_missing"
    } else {
        "storage_canonical_export_read_failed"
    };
    export_error(StorageErrorCode::Database, reason, error)
}

fn export_integrity_failure(code: StorageErrorCode, detail: impl fmt::Display) -> StorageError {
    export_error(code, "storage_canonical_export_integrity_failure", detail)
}

#[derive(Default)]
struct ExportRecordSummary {
    meta_count: u64,
    meta_records: Vec<(String, String)>,
    table_counts: BTreeMap<String, u64>,
}

impl ExportRecordSummary {
    fn observe(&mut self, table: &str, key: &str, canonical_json: String) {
        // Unknown tables are still hashed and order-checked, but cannot grow
        // the bookkeeping map. Only these five counts are checked below.
        if matches!(
            table,
            BLOCKS_BY_HEIGHT_TABLE
                | BLOCK_HEIGHT_BY_HASH_TABLE
                | RECEIPTS_BY_ID_TABLE
                | BATCH_ARCHIVE_TABLE
                | ORDERED_BY_ORDINAL_TABLE
        ) {
            *self.table_counts.entry(table.to_owned()).or_default() += 1;
        }
        if table == META_TABLE {
            self.meta_count += 1;
            if self.meta_count == 1 {
                self.meta_records.push((key.to_owned(), canonical_json));
            }
        }
    }
}

/// Read and check an export file line by line. Retain one bounded line and its
/// parsing storage, the previous table/key, the first metadata record and five
/// table counters, never the whole file. This performs the same validity checks
/// as the old reader, with a footer bounded to 64 KiB. For files the writer never
/// produces, error selection can differ: the record limit is checked after the
/// footer, an oversized single line fails the footer bound, and oversized
/// padded footers are now refused.
fn verify_canonical_export_file(path: &Path) -> StorageResult<CanonicalExportReceiptV1> {
    let mut file = fs::File::open(path).map_err(export_read_error)?;
    let length = file.metadata().map_err(export_read_error)?.len();
    if length > MAX_CANONICAL_EXPORT_BYTES {
        return Err(export_error(
            StorageErrorCode::SizeLimit,
            "storage_canonical_export_size_limit",
            "export exceeds its closed byte bound",
        ));
    }
    // The footer is the last line. Read it from the tail first, as the
    // whole-file reader did before it looked at any record.
    let tail_length = length.min(CANONICAL_EXPORT_TAIL_BYTES);
    let tail_len = usize::try_from(tail_length).map_err(|_| {
        export_error(
            StorageErrorCode::SizeLimit,
            "storage_canonical_export_size_limit",
            "export tail exceeds addressable memory",
        )
    })?;
    let mut tail = vec![0_u8; tail_len];
    file.seek(SeekFrom::Start(length - tail_length))
        .and_then(|_| file.read_exact(&mut tail))
        .map_err(export_read_error)?;
    if tail.is_empty() || !tail.ends_with(b"\n") {
        return Err(export_integrity_failure(
            StorageErrorCode::CorruptRecord,
            "export is empty or lacks its terminal newline",
        ));
    }
    let footer_start = match tail[..tail.len() - 1]
        .iter()
        .rposition(|byte| *byte == b'\n')
    {
        Some(position) => length - tail_length + position as u64 + 1,
        None if tail_length == length => {
            return Err(export_error(
                StorageErrorCode::SizeLimit,
                "storage_canonical_export_size_limit",
                "export has an invalid record count",
            ));
        }
        None => {
            return Err(export_integrity_failure(
                StorageErrorCode::CorruptRecord,
                "footer exceeds its closed byte bound",
            ));
        }
    };
    let footer_offset = usize::try_from(footer_start - (length - tail_length)).map_err(|_| {
        export_integrity_failure(
            StorageErrorCode::CorruptRecord,
            "footer offset exceeds tail bounds",
        )
    })?;
    let footer_line = &tail[footer_offset..tail.len() - 1];
    let footer: CanonicalExportFooterV1 = serde_json::from_slice(footer_line)
        .map_err(|error| export_integrity_failure(StorageErrorCode::CorruptRecord, error))?;
    if footer.schema != CANONICAL_EXPORT_FOOTER_SCHEMA {
        return Err(export_error(
            StorageErrorCode::UnsupportedSchema,
            "storage_canonical_export_integrity_failure",
            "footer schema is unsupported",
        ));
    }
    drop(tail);

    file.seek(SeekFrom::Start(0)).map_err(export_read_error)?;
    let mut reader = io::BufReader::with_capacity(1 << 20, file).take(footer_start);
    let mut hasher = canonical_export_hasher();
    let mut line = Vec::new();
    let mut record_count = 0_u64;
    let mut previous: Option<(String, String)> = None;
    let mut out_of_order = false;
    let mut summary = ExportRecordSummary::default();
    loop {
        line.clear();
        let read = (&mut reader)
            .take(MAX_CANONICAL_EXPORT_LINE_BYTES + 1)
            .read_until(b'\n', &mut line)
            .map_err(export_read_error)?;
        if read == 0 {
            break;
        }
        if line.last() != Some(&b'\n') {
            return Err(export_integrity_failure(
                StorageErrorCode::CorruptRecord,
                "record line exceeds its closed byte bound",
            ));
        }
        record_count += 1;
        if record_count > MAX_CANONICAL_EXPORT_RECORDS as u64 {
            return Err(export_error(
                StorageErrorCode::SizeLimit,
                "storage_canonical_export_size_limit",
                "export has an invalid record count",
            ));
        }
        hasher.update(&line);
        let record: CanonicalExportRecordV1 = serde_json::from_slice(&line[..line.len() - 1])
            .map_err(|error| export_integrity_failure(StorageErrorCode::CorruptRecord, error))?;
        if record.schema != CANONICAL_EXPORT_RECORD_SCHEMA
            || record.table.is_empty()
            || record.key.is_empty()
            || record.canonical_json.len() > MAX_CURRENT_STATE_BYTES
            || serde_json::from_str::<serde_json::Value>(&record.canonical_json).is_err()
        {
            return Err(export_integrity_failure(
                StorageErrorCode::CorruptRecord,
                "record schema, key, or canonical JSON is invalid",
            ));
        }
        let CanonicalExportRecordV1 {
            table,
            key,
            canonical_json,
            ..
        } = record;
        if previous
            .as_ref()
            .is_some_and(|(previous_table, previous_key)| {
                (previous_table, previous_key) >= (&table, &key)
            })
        {
            out_of_order = true;
        }
        summary.observe(&table, &key, canonical_json);
        previous = Some((table, key));
    }
    if footer.record_count != record_count
        || footer.records_sha3_384 != crate::integrity::to_hex(&hasher.finalize())
    {
        return Err(export_integrity_failure(
            StorageErrorCode::IntegrityFailure,
            "footer count or authenticated record root is invalid",
        ));
    }
    if out_of_order {
        return Err(export_integrity_failure(
            StorageErrorCode::CorruptRecord,
            "records are duplicated or not in canonical table/key order",
        ));
    }
    if summary.meta_count != 1 || summary.meta_records[0].0 != "store-meta-v1" {
        return Err(export_integrity_failure(
            StorageErrorCode::CorruptRecord,
            "export does not contain exactly one metadata record",
        ));
    }
    let meta: TransactionalStoreMetaV1 =
        serde_json::from_str(&summary.meta_records[0].1).map_err(|error| {
            export_error(
                StorageErrorCode::CorruptRecord,
                "storage_canonical_export_integrity_failure",
                error,
            )
        })?;
    meta.validate().map_err(|error| {
        export_error(
            error.code(),
            "storage_canonical_export_integrity_failure",
            error,
        )
    })?;
    let retained_block_count = meta
        .finalized_height
        .checked_sub(meta.history_base_height)
        .ok_or_else(|| {
            export_error(
                StorageErrorCode::CountMismatch,
                "storage_canonical_export_integrity_failure",
                "history base exceeds finalized height",
            )
        })?;
    let count =
        |table: &str| -> u64 { summary.table_counts.get(table).copied().unwrap_or_default() };
    if footer.finalized_height != meta.finalized_height
        || count(BLOCKS_BY_HEIGHT_TABLE) != retained_block_count
        || count(BLOCK_HEIGHT_BY_HASH_TABLE) != retained_block_count
        || count(RECEIPTS_BY_ID_TABLE) != meta.receipt_count
        || count(BATCH_ARCHIVE_TABLE) != retained_block_count
        || count(ORDERED_BY_ORDINAL_TABLE) != meta.ordered_batch_count
    {
        return Err(export_error(
            StorageErrorCode::CountMismatch,
            "storage_canonical_export_integrity_failure",
            "logical table counts disagree with exported metadata",
        ));
    }
    Ok(CanonicalExportReceiptV1 {
        schema: CANONICAL_EXPORT_RECEIPT_SCHEMA.to_owned(),
        finalized_height: footer.finalized_height,
        record_count,
        records_sha3_384: footer.records_sha3_384,
    })
}

#[cfg(test)]
mod summary_tests {
    use super::*;

    #[test]
    fn canonical_export_summary_retains_only_first_meta() {
        let mut summary = ExportRecordSummary::default();
        for index in 0..1_000 {
            summary.observe(META_TABLE, &format!("meta-{index}"), "x".repeat(1024));
        }
        assert_eq!(summary.meta_count, 1_000);
        assert_eq!(summary.meta_records.len(), 1);
        assert_eq!(summary.meta_records[0].0, "meta-0");
    }

    #[test]
    fn canonical_export_summary_counts_only_checked_tables() {
        let mut summary = ExportRecordSummary::default();
        for index in 0..1_000 {
            summary.observe(&format!("unknown-{index}"), "key", "null".into());
        }
        for table in [
            BLOCKS_BY_HEIGHT_TABLE,
            BLOCK_HEIGHT_BY_HASH_TABLE,
            RECEIPTS_BY_ID_TABLE,
            BATCH_ARCHIVE_TABLE,
            ORDERED_BY_ORDINAL_TABLE,
        ] {
            summary.observe(table, "key-1", "null".into());
            summary.observe(table, "key-2", "null".into());
            assert_eq!(summary.table_counts.get(table), Some(&2));
        }
        assert_eq!(summary.table_counts.len(), 5);
        assert!(summary.meta_records.is_empty());
    }
}
