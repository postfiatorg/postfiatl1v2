//! Pre-activation shadow of certified FastPay bodies. Historical fences and
//! snapshots keep their original certificate, including vote arrival order.
use super::*;
use postfiat_types::{
    FastLanePrimaryOperationV1, FastPayCertificateV1, FastPayFenceOriginV1,
    FastPayRecoveryDecisionV1,
};

const NAME: &str = "fastpay_certificates_v1";
pub(super) const TABLE: TableDefinition<&[u8], &[u8]> = TableDefinition::new(NAME);
pub(super) const MARKER: &[u8] = b"fastpay_certificate_tip_v1";

#[derive(Clone, Copy)]
pub(super) enum ShadowCheck<'a> {
    Log,
    Require,
    Archive(&'a LedgerState),
}

fn fault(message: impl Into<String>) -> StorageError {
    StorageError::new(StorageErrorCode::CorruptRecord, message)
}

fn certificate_key(lock: &str) -> StorageResult<Vec<u8>> {
    if lock.len() == 96 && !lock.bytes().any(|b| b.is_ascii_uppercase()) {
        if let Some(id) = crate::integrity::from_hex(lock) {
            let mut key = b"fastpay_certificate/".to_vec();
            key.extend(id);
            return Ok(key);
        }
    }
    Err(StorageError::new(
        StorageErrorCode::NonCanonicalKey,
        "invalid FastPay lock id",
    ))
}

fn expected_body(fence: &FastPayVersionFenceV1) -> StorageResult<Option<Vec<u8>>> {
    fence.validate_shape().map_err(fault)?;
    fence
        .certificate
        .as_ref()
        .map(|c| encode_json(c, MAX_CURRENT_STATE_BYTES))
        .transpose()
}

fn check<T: ReadableTable<&'static [u8], &'static [u8]>>(
    table: &T,
    fence: &FastPayVersionFenceV1,
    key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<()> {
    let observed = read_authenticated(
        table,
        NAME,
        &certificate_key(&fence.lock_id)?,
        MAX_CURRENT_STATE_BYTES,
        key,
        counters,
    )?;
    if observed != expected_body(fence)? {
        return Err(fault(format!(
            "FastPay certificate differs from embedded fence {}",
            fence.lock_id
        )));
    }
    Ok(())
}

pub(super) fn verify_ledger<T: ReadableTable<&'static [u8], &'static [u8]>>(
    table: &T,
    ledger: &LedgerState,
    key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<()> {
    let mut locks = BTreeSet::new();
    for fence in &ledger.fastpay_version_fences {
        check(table, fence, key, counters)?;
        if fence.certificate.is_some() && !locks.insert(&fence.lock_id) {
            return Err(fault("duplicate confirmed FastPay lock"));
        }
    }
    if table.len().map_err(database_error)? != locks.len() as u64 {
        return Err(fault("FastPay certificate table contains surplus records"));
    }
    Ok(())
}

fn insert_if_absent(
    table: &mut redb::Table<'_, &[u8], &[u8]>,
    lock: &str,
    body: &FastPayCertificateV1,
    key: &IntegrityKey,
    counters: &WorkCounterState,
) -> StorageResult<()> {
    let id = certificate_key(lock)?;
    if table.get(id.as_slice()).map_err(database_error)?.is_none() {
        insert_authenticated(
            table,
            NAME,
            id.as_slice(),
            &encode_json(body, MAX_CURRENT_STATE_BYTES)?,
            MAX_CURRENT_STATE_BYTES,
            key,
            counters,
        )?;
    }
    Ok(())
}

// Pruning can advance the retained base without changing the certified tip.
fn tip_binding(tip: &ChainTipState) -> StorageResult<Vec<u8>> {
    encode_json(
        &(
            &tip.chain_id,
            &tip.genesis_hash,
            tip.height,
            &tip.block_hash,
            &tip.state_root,
        ),
        MAX_META_BYTES,
    )
}

pub(super) fn mark_tip(tx: &redb::WriteTransaction, tip: &ChainTipState) -> StorageResult<()> {
    tx.open_table(LOCAL_MIGRATIONS)
        .map_err(database_error)?
        .insert(MARKER, tip_binding(tip)?.as_slice())
        .map_err(database_error)?;
    Ok(())
}

impl TransactionalStore {
    pub(super) fn initialize_fastpay_certificates(
        &self,
        tx: &redb::WriteTransaction,
        ledger: Option<&LedgerState>,
        tip: &ChainTipState,
    ) -> StorageResult<()> {
        let mut table = tx.open_table(TABLE).map_err(database_error)?;
        if let Some(ledger) = ledger {
            for fence in &ledger.fastpay_version_fences {
                if let Some(body) = &fence.certificate {
                    insert_if_absent(
                        &mut table,
                        &fence.lock_id,
                        body,
                        &self.integrity_key,
                        &self.counters,
                    )?;
                }
            }
            verify_ledger(&table, ledger, &self.integrity_key, &self.counters)?;
        }
        mark_tip(tx, tip)
    }

    pub(super) fn check_fastpay_checkpoint(
        &self,
        tx: &redb::WriteTransaction,
        ledger: Option<&LedgerState>,
    ) -> StorageResult<()> {
        if let Some(ledger) = ledger {
            verify_ledger(
                &tx.open_table(TABLE).map_err(database_error)?,
                ledger,
                &self.integrity_key,
                &self.counters,
            )?;
        }
        Ok(())
    }

    pub(super) fn check_pruned_fastpay_certificates(
        &self,
        tx: &redb::WriteTransaction,
        checkpoint: &LedgerState,
    ) -> StorageResult<()> {
        let table = tx.open_table(TABLE).map_err(database_error)?;
        for fence in &checkpoint.fastpay_version_fences {
            check(&table, fence, &self.integrity_key, &self.counters)?;
        }
        Ok(())
    }

    pub(super) fn backfill_fastpay_certificates(&self) -> StorageResult<()> {
        let read = self.database.begin_read().map_err(database_error)?;
        let meta = match read.open_table(META) {
            Ok(t) => read_meta(&t, &self.integrity_key, &self.counters)?,
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(()),
            Err(e) => return Err(database_error(e)),
        };
        let markers = read.open_table(LOCAL_MIGRATIONS).map_err(database_error)?;
        let binding = tip_binding(&meta.chain_tip("postfiat-chain-tip-v1"))?;
        if markers
            .get(MARKER)
            .map_err(database_error)?
            .is_some_and(|v| v.value() == binding)
        {
            return Ok(());
        }
        drop(markers);
        drop(read);
        let tx = self.begin_durable_write()?;
        let meta = read_meta(
            &tx.open_table(META).map_err(database_error)?,
            &self.integrity_key,
            &self.counters,
        )?;
        let ledger = read_authenticated(
            &tx.open_table(CURRENT_STATE).map_err(database_error)?,
            CURRENT_STATE_TABLE,
            STATE_LEDGER.as_bytes(),
            MAX_CURRENT_STATE_BYTES,
            &self.integrity_key,
            &self.counters,
        )?
        .map(|raw| decode_json::<LedgerState>(&raw))
        .transpose()?;
        if ledger.is_none() && meta.finalized_height > 0 {
            return Err(fault(
                "cannot backfill FastPay certificates without the certified ledger",
            ));
        }
        self.initialize_fastpay_certificates(
            &tx,
            ledger.as_ref(),
            &meta.chain_tip("postfiat-chain-tip-v1"),
        )?;
        self.commit_durable_write(tx)
    }

    pub(super) fn stage_fastpay_certificates(
        &self,
        tx: &redb::WriteTransaction,
        commit: &CommitFinalizedBlock<'_>,
        policy: ShadowCheck<'_>,
        retry: bool,
    ) -> StorageResult<()> {
        let height = commit.new_tip.height;
        let recovery = commit.receipts.iter().any(|r| {
            matches!(
                r.code.as_str(),
                "fastpay_recovery_confirmed"
                    | "fastpay_recovery_cancelled"
                    | "fastpay_recovery_certificate_revealed"
                    | "fastpay_recovery_decision_rejected"
                    | "fastpay_recovery_reveal_rejected"
            )
        });
        if !recovery && commit.block.fastpay_pre_state_effects.is_empty() {
            return Ok(());
        }
        let archive_ledger = match policy {
            ShadowCheck::Archive(ledger) => Some(ledger),
            _ => None,
        };
        let supplied = archive_ledger.or(commit.current_state.ledger);
        let persisted = if supplied.is_none() {
            read_authenticated(
                &tx.open_table(CURRENT_STATE).map_err(database_error)?,
                CURRENT_STATE_TABLE,
                STATE_LEDGER.as_bytes(),
                MAX_CURRENT_STATE_BYTES,
                &self.integrity_key,
                &self.counters,
            )?
            .map(|raw| decode_json::<LedgerState>(&raw))
            .transpose()?
        } else {
            None
        };
        let ledger = supplied.or(persisted.as_ref());
        let mut table = tx.open_table(TABLE).map_err(database_error)?;
        let strict = !matches!(policy, ShadowCheck::Log);
        let shadow = |result: StorageResult<()>| {
            if let Err(error) = result {
                eprintln!(
                    "ERROR FastPay certificate shadow fault at certified height {height}: {error}"
                );
                if strict {
                    return Err(error);
                }
            }
            Ok(())
        };

        for effect in &commit.block.fastpay_pre_state_effects {
            if let Some(body) = effect.certificate.as_ref().filter(|_| !retry) {
                insert_if_absent(
                    &mut table,
                    &effect.lock_id,
                    body,
                    &self.integrity_key,
                    &self.counters,
                )?;
            }
            shadow(check(&table, effect, &self.integrity_key, &self.counters))?;
            if effect.certificate.is_some() {
                let fence = ledger
                    .into_iter()
                    .flat_map(|state| &state.fastpay_version_fences)
                    .find(|f| f.lock_id == effect.lock_id);
                shadow(
                    fence
                        .ok_or_else(|| fault("direct FastPay fence missing from ledger"))
                        .and_then(|f| check(&table, f, &self.integrity_key, &self.counters)),
                )?;
            }
        }

        if !recovery {
            return Ok(());
        }
        let Some(ledger) = ledger else {
            return shadow(Err(fault("no certified ledger for ordered recovery check")));
        };
        // Execution has already selected the reveal under the historical v1
        // or v2 rules. Stage all new rows before checking actions: a reveal
        // and its decision can occur in the same batch.
        if !retry
            && commit
                .receipts
                .iter()
                .any(|r| r.accepted && r.code == "fastpay_recovery_confirmed")
        {
            for fence in ledger.fastpay_version_fences.iter().filter(|f| {
                f.origin == FastPayFenceOriginV1::OrderedRecovery && f.decided_at_height == height
            }) {
                let FastPayRecoveryDecisionV1::Confirmed {
                    order_digest,
                    certificate_digest,
                } = &fence.decision
                else {
                    continue;
                };
                let selected = ledger.fastpay_recovery_reveals.iter().find(|r| {
                    r.lock_id == fence.lock_id
                        && &r.order_digest == order_digest
                        && &r.certificate_digest == certificate_digest
                });
                if let Some(reveal) = selected {
                    insert_if_absent(
                        &mut table,
                        &fence.lock_id,
                        &reveal.certificate,
                        &self.integrity_key,
                        &self.counters,
                    )?;
                } else {
                    shadow(Err(fault(format!(
                        "selected FastPay reveal missing for lock {}",
                        fence.lock_id
                    ))))?;
                }
                shadow(check(&table, fence, &self.integrity_key, &self.counters))?;
            }
        }
        let batch: postfiat_types::TransactionBatch =
            serde_json::from_str(&commit.archive_entry.payload_json)
                .map_err(serialization_error)?;
        for action in &batch.fastlane_primary_transactions {
            let lock = match &action.operation {
                FastLanePrimaryOperationV1::FastPayRecoveryDecision { request } => {
                    &request.signed_order.recovery().lock_id
                }
                FastLanePrimaryOperationV1::FastPayRecoveryReveal { certificate } => {
                    &certificate.recovery().lock_id
                }
                _ => continue,
            };
            let confirmed = action.tx_id().ok().is_some_and(|id| {
                let id = crate::integrity::to_hex(&id.0);
                commit
                    .receipts
                    .iter()
                    .any(|r| r.tx_id == id && r.accepted && r.code == "fastpay_recovery_confirmed")
            });
            let Some(fence) = ledger
                .fastpay_version_fences
                .iter()
                .find(|f| &f.lock_id == lock)
            else {
                if confirmed {
                    shadow(Err(fault(format!(
                        "missing confirmed FastPay fence {lock}"
                    ))))?;
                }
                continue;
            };
            // An archive rebuild has the tip ledger, so a rejected request
            // may name a lock that will only be confirmed in a later block.
            if archive_ledger.is_some() && !confirmed {
                let historical = match fence.origin {
                    FastPayFenceOriginV1::OrderedRecovery => fence.decided_at_height <= height,
                    // A direct fence's signed decision height can precede its
                    // block. Use the certified block witness or an earlier anchor.
                    FastPayFenceOriginV1::Consensusless => {
                        commit
                            .block
                            .fastpay_pre_state_effects
                            .iter()
                            .any(|f| &f.lock_id == lock)
                            || tx
                                .open_table(HISTORY_INDEXES)
                                .map_err(database_error)?
                                .get(fastpay_anchor_key(lock)?.as_slice())
                                .map_err(database_error)?
                                .is_some()
                    }
                };
                if !historical {
                    continue;
                }
            }
            shadow(check(&table, fence, &self.integrity_key, &self.counters))?;
        }
        Ok(())
    }
}

impl TransactionalReadSnapshot {
    /// Audit the complete shadow and export the historical ledger from one tip.
    pub fn ledger_with_verified_fastpay_certificates(&self) -> StorageResult<LedgerState> {
        let ledger = self
            .current_state::<LedgerState>(STATE_LEDGER)?
            .ok_or_else(|| fault("certified ledger missing"))?;
        verify_ledger(
            &self.transaction.open_table(TABLE).map_err(database_error)?,
            &ledger,
            &self.integrity_key,
            &self.counters,
        )?;
        Ok(ledger)
    }

    /// Original embedded certificate bytes, decoded at this read transaction's tip.
    pub fn fastpay_certificate(
        &self,
        lock_id: &str,
    ) -> StorageResult<Option<FastPayCertificateV1>> {
        let id = certificate_key(lock_id)?;
        let table = self.transaction.open_table(TABLE).map_err(database_error)?;
        read_authenticated(
            &table,
            NAME,
            &id,
            MAX_CURRENT_STATE_BYTES,
            &self.integrity_key,
            &self.counters,
        )?
        .map(|bytes| decode_json(&bytes))
        .transpose()
    }
}
