use super::*;

// Keyed commits keep the original effect in the certified block. Both indexes
// point into that same authenticated block. A leading 1 distinguishes this
// encoding from the existing JSON rows, including standalone checkpoint anchors.
fn location(height: u64, index: u32) -> [u8; 13] {
    let mut bytes = [0; 13];
    bytes[0] = 1;
    bytes[1..9].copy_from_slice(&height.to_be_bytes());
    bytes[9..].copy_from_slice(&index.to_be_bytes());
    bytes
}

pub(super) fn anchor_bytes(
    effect: &FastPayVersionFenceV1,
    height: u64,
    index: u32,
    keyed: bool,
) -> StorageResult<Vec<u8>> {
    if keyed {
        return Ok(location(height, index).to_vec());
    }
    encode_json(
        &StoredFastPayAnchorV1 {
            schema: STORED_FASTPAY_ANCHOR_SCHEMA.into(),
            finalized_height: height,
            effect: effect.clone(),
        },
        MAX_RECORD_BYTES,
    )
}

pub(super) fn order_bytes(entry: &FastPayOrderIndexEntryV1, keyed: bool) -> StorageResult<Vec<u8>> {
    if keyed {
        return Ok(location(entry.block_height, entry.effect_index).to_vec());
    }
    encode_json(entry, MAX_RECORD_BYTES)
}

fn corrupt_location() -> StorageError {
    StorageError::new(
        StorageErrorCode::CorruptRecord,
        "invalid FastPay block effect location",
    )
}

fn resolve(
    raw: &[u8],
    block: impl FnOnce(u64) -> StorageResult<Option<BlockRecord>>,
) -> StorageResult<(u64, u32, FastPayVersionFenceV1)> {
    let bytes: &[u8; 13] = raw.try_into().map_err(|_| corrupt_location())?;
    let mut height_bytes = [0_u8; 8];
    height_bytes.copy_from_slice(&bytes[1..9]);
    let mut index_bytes = [0_u8; 4];
    index_bytes.copy_from_slice(&bytes[9..]);
    let height = u64::from_be_bytes(height_bytes);
    let index = u32::from_be_bytes(index_bytes);
    let mut block = block(height)?
        .filter(|b| b.header.height == height)
        .ok_or_else(corrupt_location)?;
    if index as usize >= block.fastpay_pre_state_effects.len() {
        return Err(corrupt_location());
    }
    Ok((
        height,
        index,
        block.fastpay_pre_state_effects.swap_remove(index as usize),
    ))
}

pub(super) fn anchor(
    raw: &[u8],
    block: impl FnOnce(u64) -> StorageResult<Option<BlockRecord>>,
) -> StorageResult<StoredFastPayAnchorV1> {
    if raw.first() != Some(&1) {
        return decode_json(raw);
    }
    let (finalized_height, _, effect) = resolve(raw, block)?;
    Ok(StoredFastPayAnchorV1 {
        schema: STORED_FASTPAY_ANCHOR_SCHEMA.into(),
        finalized_height,
        effect,
    })
}

pub(super) fn order(
    raw: &[u8],
    block: impl FnOnce(u64) -> StorageResult<Option<BlockRecord>>,
) -> StorageResult<FastPayOrderIndexEntryV1> {
    if raw.first() != Some(&1) {
        return decode_json(raw);
    }
    let (height, index, effect) = resolve(raw, block)?;
    fastpay_order_index_entry_from_effect(&effect, height, index).ok_or_else(corrupt_location)
}

pub(super) fn block_at<B: ReadableTable<&'static [u8], &'static [u8]>>(
    blocks: &B,
    height: u64,
    integrity_key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<Option<BlockRecord>> {
    read_authenticated(
        blocks,
        BLOCKS_BY_HEIGHT_TABLE,
        &ordered_u64_key(height),
        MAX_RECORD_BYTES,
        integrity_key,
        counters,
    )?
    .map(|raw| decode_json(&raw))
    .transpose()
}

impl TransactionalReadSnapshot {
    fn fastpay_index_bytes(&self, key: &[u8]) -> StorageResult<Option<Vec<u8>>> {
        let indexes = self
            .transaction
            .open_table(HISTORY_INDEXES)
            .map_err(database_error)?;
        read_authenticated(
            &indexes,
            HISTORY_INDEXES_TABLE,
            key,
            MAX_RECORD_BYTES,
            &self.integrity_key,
            &self.counters,
        )
    }
    pub(super) fn anchor_at(
        &self,
        lock_id: &str,
    ) -> StorageResult<Option<(u64, FastPayVersionFenceV1)>> {
        let record = self
            .fastpay_index_bytes(&fastpay_anchor_key(lock_id)?)?
            .map(|raw| anchor(&raw, |h| self.block(h)))
            .transpose()?;
        checked_anchor(record, lock_id)
    }
    pub(super) fn order_at(
        &self,
        order_hash: &str,
    ) -> StorageResult<Option<FastPayOrderIndexEntryV1>> {
        self.fastpay_index_bytes(&fastpay_order_index_key(order_hash)?)?
            .map(|raw| order(&raw, |h| self.block(h)))
            .transpose()
    }
}

/// Order rows that confirmed FastPay anchors lack (stores written before the
/// order index existed). An anchor from a retained block takes that block's
/// height and effect position; a checkpoint anchor takes its anchor height and
/// position 0, as in `verify_logical_integrity`.
pub(super) fn missing_order_entries<I, B>(
    indexes: &I,
    blocks: Option<&B>,
    integrity_key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<Vec<(Vec<u8>, Vec<u8>)>>
where
    I: ReadableTable<&'static [u8], &'static [u8]>,
    B: ReadableTable<&'static [u8], &'static [u8]>,
{
    counters.full_history_scans.fetch_add(1, Ordering::Relaxed);
    let mut anchor_keys = Vec::new();
    for entry in indexes.iter().map_err(database_error)? {
        let (key, _) = entry.map_err(database_error)?;
        if key.value().starts_with(FASTPAY_ANCHOR_KEY_PREFIX) {
            anchor_keys.push(key.value().to_vec());
        }
    }
    let mut missing = BTreeMap::new();
    for key in anchor_keys {
        let Some(raw) = read_authenticated(
            indexes,
            HISTORY_INDEXES_TABLE,
            &key,
            MAX_RECORD_BYTES,
            integrity_key,
            counters,
        )?
        else {
            continue;
        };
        let load = |height| match blocks {
            Some(table) => block_at(table, height, integrity_key, counters),
            None => Ok(None),
        };
        let keyed = raw.first() == Some(&1);
        let (height, index, effect) = if keyed {
            resolve(&raw, load)?
        } else {
            let anchor: StoredFastPayAnchorV1 = decode_json(&raw)?;
            let index = load(anchor.finalized_height)?
                .and_then(|b| {
                    b.fastpay_pre_state_effects
                        .iter()
                        .position(|e| e.lock_id == anchor.effect.lock_id)
                })
                .unwrap_or(0);
            (anchor.finalized_height, index as u32, anchor.effect)
        };
        if key != fastpay_anchor_key(&effect.lock_id)? {
            return Err(corrupt_location());
        }
        let Some(entry) = fastpay_order_index_entry_from_effect(&effect, height, index) else {
            continue;
        };
        let order_key = fastpay_order_index_key(&entry.order_hash)?;
        if indexes
            .get(order_key.as_slice())
            .map_err(database_error)?
            .is_none()
        {
            missing.insert(order_key, order_bytes(&entry, keyed)?);
        }
    }
    Ok(missing.into_iter().collect())
}

/// Populate or verify the acceleration index for confirmed consensusless
/// FastPay effects already authenticated by a retained-history checkpoint.
pub(super) fn write_block_anchors(
    transaction: &redb::WriteTransaction,
    block: &BlockRecord,
    keyed: bool,
    integrity_key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<()> {
    let mut indexes = transaction
        .open_table(HISTORY_INDEXES)
        .map_err(database_error)?;
    let mut lock_ids = BTreeSet::new();
    for (effect_index, effect) in block.fastpay_pre_state_effects.iter().enumerate() {
        effect.validate_shape().map_err(|error| {
            StorageError::new(
                StorageErrorCode::CorruptRecord,
                format!("retained FastPay block effect is invalid: {error}"),
            )
        })?;
        if !lock_ids.insert(effect.lock_id.as_str()) {
            return Err(StorageError::new(
                StorageErrorCode::CorruptRecord,
                "retained FastPay block contains a duplicate lock id",
            ));
        }
        let key = fastpay_anchor_key(&effect.lock_id)?;
        let anchor_value = anchor_bytes(effect, block.header.height, effect_index as u32, keyed)?;
        if let Some(raw) = read_authenticated(
            &indexes,
            HISTORY_INDEXES_TABLE,
            &key,
            MAX_RECORD_BYTES,
            integrity_key,
            counters,
        )? {
            if raw != anchor_value {
                return Err(StorageError::new(
                    StorageErrorCode::InitializationConflict,
                    "retained FastPay block anchor conflicts with another canonical effect",
                ));
            }
        } else {
            insert_authenticated(
                &mut indexes,
                HISTORY_INDEXES_TABLE,
                &key,
                &anchor_value,
                MAX_RECORD_BYTES,
                integrity_key,
                counters,
            )?;
        }
        if let Some(order_entry) =
            fastpay_order_index_entry_from_effect(effect, block.header.height, effect_index as u32)
        {
            let order_key = fastpay_order_index_key(&order_entry.order_hash)?;
            let order_value = order_bytes(&order_entry, keyed)?;
            if let Some(raw) = read_authenticated(
                &indexes,
                HISTORY_INDEXES_TABLE,
                &order_key,
                MAX_RECORD_BYTES,
                integrity_key,
                counters,
            )? {
                if raw != order_value {
                    return Err(StorageError::new(
                        StorageErrorCode::InitializationConflict,
                        "retained FastPay order index conflicts with another canonical effect",
                    ));
                }
            } else {
                insert_authenticated(
                    &mut indexes,
                    HISTORY_INDEXES_TABLE,
                    &order_key,
                    &order_value,
                    MAX_RECORD_BYTES,
                    integrity_key,
                    counters,
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn write_checkpoint_anchors(
    transaction: &redb::WriteTransaction,
    ledger: &LedgerState,
    finalized_height: u64,
    integrity_key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<()> {
    let mut indexes = transaction
        .open_table(HISTORY_INDEXES)
        .map_err(database_error)?;
    let mut lock_ids = BTreeSet::new();
    for effect in ledger.fastpay_version_fences.iter().filter(|effect| {
        effect.origin == postfiat_types::FastPayFenceOriginV1::Consensusless
            && matches!(
                effect.decision,
                postfiat_types::FastPayRecoveryDecisionV1::Confirmed { .. }
            )
    }) {
        effect.validate_shape().map_err(|error| {
            StorageError::new(
                StorageErrorCode::CorruptRecord,
                format!("retained FastPay effect is invalid: {error}"),
            )
        })?;
        if !lock_ids.insert(effect.lock_id.as_str()) {
            return Err(StorageError::new(
                StorageErrorCode::CorruptRecord,
                "retained FastPay effect lock id is duplicated",
            ));
        }
        let key = fastpay_anchor_key(&effect.lock_id)?;
        let record = StoredFastPayAnchorV1 {
            schema: STORED_FASTPAY_ANCHOR_SCHEMA.to_owned(),
            finalized_height,
            effect: effect.clone(),
        };
        if let Some(raw) = read_authenticated(
            &indexes,
            HISTORY_INDEXES_TABLE,
            &key,
            MAX_RECORD_BYTES,
            integrity_key,
            counters,
        )? {
            if decode_json::<StoredFastPayAnchorV1>(&raw)? != record {
                return Err(StorageError::new(
                    StorageErrorCode::InitializationConflict,
                    "retained FastPay anchor index conflicts with checkpoint state",
                ));
            }
            continue;
        }
        insert_authenticated(
            &mut indexes,
            HISTORY_INDEXES_TABLE,
            &key,
            &encode_json(&record, MAX_RECORD_BYTES)?,
            MAX_RECORD_BYTES,
            integrity_key,
            counters,
        )?;
        if let Some(order_entry) =
            fastpay_order_index_entry_from_effect(effect, finalized_height, 0)
        {
            let order_key = fastpay_order_index_key(&order_entry.order_hash)?;
            if let Some(raw) = read_authenticated(
                &indexes,
                HISTORY_INDEXES_TABLE,
                &order_key,
                MAX_RECORD_BYTES,
                integrity_key,
                counters,
            )? {
                if decode_json::<FastPayOrderIndexEntryV1>(&raw)? != order_entry {
                    return Err(StorageError::new(
                        StorageErrorCode::InitializationConflict,
                        "retained FastPay order index conflicts with checkpoint state",
                    ));
                }
            } else {
                insert_authenticated(
                    &mut indexes,
                    HISTORY_INDEXES_TABLE,
                    &order_key,
                    &encode_json(&order_entry, MAX_RECORD_BYTES)?,
                    MAX_RECORD_BYTES,
                    integrity_key,
                    counters,
                )?;
            }
        }
    }
    Ok(())
}
