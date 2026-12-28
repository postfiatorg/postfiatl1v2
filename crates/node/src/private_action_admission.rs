//! Validator-owned admission of user-proven private actions (W-1, S3).
//!
//! A wallet proves a shielded action on its device. `private_action_submit`
//! recomputes its intent id, strictly decodes the action, runs the execution
//! path's own verification against the finalized state, builds the canonical
//! atomic batch and reserves it durably before any transport. The round
//! service later dispatches exactly that reserved batch; `private_action_receipt`
//! is a read-only view of the record and of the chain.

use super::*;
use std::fs::{self, File, OpenOptions};

// The intent id, action hash, strict decode and receipt shape are the
// contract in `postfiat_types::private_actions_v1` (fixtures under
// crates/node/tests/fixtures/private-actions-v1/).
pub const PRIVATE_ACTION_RECORD_SCHEMA: &str = "postfiat.private_action_admission.record.v1";
pub const PRIVATE_ACTION_RECEIPT_SCHEMA: &str = "postfiat.private_action_receipt.v1";
pub const PRIVATE_ACTION_POOL_ID: &str = "asset-orchard-v1";
pub const PRIVATE_ACTION_MAX_JSON_BYTES: usize = 1024 * 1024;
const ADMISSION_DIR: &str = "private_action_admission";
const ADMISSION_LOG: &str = "records.jsonl";
const ADMISSION_LOCK: &str = "admission.lock";

/// The submit domain: the intent domain plus the pool and the gateway's session
/// scope, which are checked and recorded but not part of the intent hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateActionSubmitDomain {
    pub chain_id: String,
    pub genesis_hash: String,
    pub protocol_version: u32,
    pub pool_id: String,
    pub session_scope: String,
}

impl PrivateActionSubmitDomain {
    pub fn intent_domain(&self) -> postfiat_types::PrivateActionDomain {
        postfiat_types::PrivateActionDomain {
            chain_id: self.chain_id.clone(),
            genesis_hash: self.genesis_hash.clone(),
            protocol_version: self.protocol_version,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivateActionSubmitRequest {
    pub domain: PrivateActionSubmitDomain,
    pub intent_id: String,
    pub action_json: String,
    pub action_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrivateActionState {
    Queued,
    Dispatched,
    Accepted,
    Rejected,
    Unknown,
    /// An unincluded reservation released by the service or operator.
    /// A resubmission can supersede it with a fresh record.
    Abandoned,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionInclusion {
    pub height: u64,
    pub block_hash: String,
    pub state_root: String,
    pub receipt_ids: Vec<String>,
    /// The block certificate and consensus-v2 commit exactly as the `blocks`
    /// read exposes them for a finalized block.
    pub certificate_id: String,
    pub certificate: serde_json::Value,
    /// The certificate in the node's own serialization (field order kept).
    pub certificate_json: String,
    pub consensus_v2_commit: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionOutcome {
    pub accepted: bool,
    pub code: String,
    pub message: String,
    pub fee_charged: u64,
    /// `applied` for an included batch; `none` for a refused atomic batch,
    /// which is never committed and so charges no fee.
    pub state_effects: String,
    pub inclusion: Option<PrivateActionInclusion>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionRecord {
    pub schema: String,
    pub intent_id: String,
    pub domain: PrivateActionSubmitDomain,
    pub action_hash: String,
    pub action_kind: String,
    pub action_json: String,
    pub batch_id: String,
    /// The exact canonical batch bytes; every dispatch sends these.
    pub batch_json: String,
    pub state: PrivateActionState,
    pub received_height: u64,
    pub dispatch_count: u32,
    pub outcome: Option<PrivateActionOutcome>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionSubmitReport {
    pub schema: String,
    pub existing: bool,
    pub record: PrivateActionRecord,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionReceiptReport {
    pub schema: String,
    pub intent_id: String,
    /// `pending_unknown` when this node holds no record for the intent.
    pub state: String,
    pub record: Option<PrivateActionRecord>,
    /// The same outcome in the wallet contract's receipt shape.
    pub contract_receipt: Option<postfiat_types::PrivateReceiptResponse>,
}

pub const PRIVATE_ACTION_FINALITY_KIND: &str = "validator_quorum_block_certificate_v1";

fn contract_receipt(record: &PrivateActionRecord) -> postfiat_types::PrivateReceiptResponse {
    let state = match record.state {
        PrivateActionState::Queued => postfiat_types::PrivateAdmissionState::Queued,
        PrivateActionState::Dispatched => postfiat_types::PrivateAdmissionState::Dispatched,
        PrivateActionState::Accepted => postfiat_types::PrivateAdmissionState::Accepted,
        PrivateActionState::Rejected => postfiat_types::PrivateAdmissionState::Rejected,
        PrivateActionState::Unknown => postfiat_types::PrivateAdmissionState::Unknown,
        PrivateActionState::Abandoned => postfiat_types::PrivateAdmissionState::Abandoned,
    };
    let abandoned = record.state == PrivateActionState::Abandoned;
    let outcome = record.outcome.as_ref();
    let inclusion = outcome.and_then(|outcome| outcome.inclusion.as_ref());
    postfiat_types::PrivateReceiptResponse {
        schema: postfiat_types::PRIVATE_ACTIONS_SCHEMA_V1.to_string(),
        intent_id: record.intent_id.clone(),
        state,
        action_hash: record.action_hash.clone(),
        batch_id: record.batch_id.clone(),
        transaction_id: inclusion.and_then(|inclusion| inclusion.receipt_ids.first().cloned()),
        inclusion_height: inclusion.map(|inclusion| inclusion.height),
        block_hash: inclusion.map(|inclusion| inclusion.block_hash.clone()),
        state_root: inclusion.map(|inclusion| inclusion.state_root.clone()),
        // An abandonment is not a chain outcome: no accepted flag and no fee.
        accepted: outcome
            .filter(|_| !abandoned)
            .map(|outcome| outcome.accepted),
        code: outcome.map(|outcome| outcome.code.clone()),
        fee: outcome
            .filter(|_| !abandoned)
            .map(|outcome| outcome.fee_charged),
        finality: inclusion.map(|inclusion| postfiat_types::PrivateFinalityEvidence {
            kind: PRIVATE_ACTION_FINALITY_KIND.to_string(),
            height: inclusion.height,
            block_hash: inclusion.block_hash.clone(),
            state_root: inclusion.state_root.clone(),
            quorum: inclusion.certificate["quorum"].as_u64().unwrap_or(0) as u32,
            validator_count: inclusion.certificate["validators"]
                .as_array()
                .map_or(0, |validators| validators.len() as u32),
            certificate_json: inclusion.certificate_json.clone(),
        }),
        abandon_reason: outcome
            .filter(|_| abandoned)
            .map(|outcome| outcome.message.clone()),
    }
}

/// A refusal that carries a stable code (the execution's own code for a
/// verification failure).
fn refused(code: &str, message: impl Into<String>) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{code}: {}", message.into()),
    )
}

pub fn private_action_intent_id(
    domain: &postfiat_types::PrivateActionDomain,
    action_json: &str,
) -> io::Result<String> {
    postfiat_types::private_intent_id(domain, action_json)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// The contract's deduplication hash: the canonical bytes of the strictly
/// decoded action, so a re-encoded copy of a reserved action is a duplicate.
pub fn private_action_hash_for_json(action_json: &str) -> io::Result<String> {
    let action = decode_private_action(action_json)?;
    postfiat_types::private_action_hash(&action)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn is_lower_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Decodes a public action with the strict pool allowlist and nested field checks.
pub fn decode_private_action(action_json: &str) -> io::Result<ShieldedAction> {
    postfiat_types::parse_private_public_action(action_json)
        .map_err(|code| refused(code, "action_json is not an admissible public action"))
}

fn valid_scope(scope: &str) -> bool {
    !scope.is_empty()
        && scope.len() <= 128
        && scope
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._:-".contains(&b))
}

fn public_pool_matches(action: &ShieldedAction, pool: &str) -> bool {
    match action {
        ShieldedAction::PqPaymentV1(_) => pool == postfiat_types::pq_payment::POOL_ID,
        ShieldedAction::AssetOrchardIngressV2(a) => {
            pool == PRIVATE_ACTION_POOL_ID && a.pool_id == pool
        }
        ShieldedAction::AssetOrchardPrivateEgressV1(a) => {
            pool == PRIVATE_ACTION_POOL_ID && a.pool_id == pool
        }
        ShieldedAction::ShieldedSwapV1(a) => {
            pool == PRIVATE_ACTION_POOL_ID
                && serde_json::from_str::<serde_json::Value>(&a.swap_json)
                    .is_ok_and(|v| v["pool_id"].as_str() == Some(pool))
        }
        _ => false,
    }
}

pub fn private_action_kind(action: &ShieldedAction) -> &'static str {
    match action {
        ShieldedAction::AssetOrchardIngressV2(_) => "asset_orchard_ingress_v2",
        ShieldedAction::AssetOrchardPrivateEgressV1(_) => "asset_orchard_private_egress_v1",
        ShieldedAction::ShieldedSwapV1(_) => "shielded_swap_v1",
        ShieldedAction::PqPaymentV1(_) => "pq_payment_v1",
        _ => "not_admitted",
    }
}

// Only unsigned, proof-independent bytes enter these keys. Use the same
// header and L1 context as the proof transcript.
#[derive(Clone, PartialEq, Eq)]
struct PqReservation {
    statement: String,
    keys: Vec<String>,
}

fn pq_reservation(
    payment: &postfiat_types::pq_payment::PqPayment,
    domain: &PrivateActionSubmitDomain,
) -> io::Result<PqReservation> {
    use postfiat_types::pq_payment::{Chain, UNSIGNED_HEADER_LEN};
    let (terms, _, inner) = payment.parts().map_err(|e| refused("pq_encoding", e))?;
    let genesis = hex_to_bytes(&domain.genesis_hash)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or_else(|| refused("private_action_wrong_domain", "invalid genesis"))?;
    let chain = Chain {
        id: &domain.chain_id,
        genesis,
        protocol: domain.protocol_version,
    };
    let mut raw = Sha384::new();
    raw.update(b"PFT-SH-TXCTX-V3");
    raw.update(&inner[..UNSIGNED_HEADER_LEN]);
    let statement = bytes_to_hex(&terms.statement_context(chain, raw.finalize().into()));
    let mut keys = Vec::with_capacity(5);
    for serial in inner[112..208].chunks_exact(48) {
        keys.push(format!("serial:{}", bytes_to_hex(serial)));
    }
    for output in inner[208..304].chunks_exact(48) {
        keys.push(format!("output:{}", bytes_to_hex(output)));
    }
    if let Some(auth) = terms.account {
        keys.push(format!(
            "payer:{}:{}",
            bytes_to_hex(&auth.id),
            auth.sequence
        ));
    }
    Ok(PqReservation { statement, keys })
}

fn pending(state: PrivateActionState) -> bool {
    matches!(
        state,
        PrivateActionState::Queued | PrivateActionState::Dispatched | PrivateActionState::Unknown
    )
}

pub(super) const MAX_PENDING_BYTES_PER_PEER: usize = PRIVATE_ACTION_MAX_JSON_BYTES;
pub(super) const MAX_PENDING_BYTES: usize = 8 * PRIVATE_ACTION_MAX_JSON_BYTES;
const QUEUE_LIFETIME_BLOCKS: u64 = 64;

/// The append-only, fsync'd admission log. The last line for an intent is its
/// current record.
pub struct PrivateActionAdmissionStore {
    dir: PathBuf,
    index: AdmissionIndex,
    cacheable: bool,
    _lock: File,
}

#[derive(Default)]
struct AdmissionIndex {
    records: BTreeMap<String, PrivateActionRecord>,
    by_action_hash: BTreeMap<String, String>,
    by_batch_id: BTreeMap<String, String>,
    statements: BTreeMap<String, String>,
    conflicts: BTreeMap<String, String>,
    pq_reservations: BTreeMap<String, PqReservation>,
    pending_bytes: usize,
    pq_pending_by_peer: BTreeMap<String, usize>,
    peer_by_intent: BTreeMap<String, String>,
}

// Keep one process-local index. The file lock protects both the durable append
// and publication of the cache. Another process's write forces reconstruction.
#[derive(PartialEq, Eq)]
struct LogStamp {
    length: u64,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    inode: u64,
}
fn log_stamp(path: &Path) -> io::Result<Option<LogStamp>> {
    match fs::metadata(path) {
        Ok(m) => Ok(Some(LogStamp {
            length: m.len(),
            modified: m.modified()?,
            #[cfg(unix)]
            inode: std::os::unix::fs::MetadataExt::ino(&m),
        })),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
type CachedIndex = (PathBuf, Option<LogStamp>, AdmissionIndex);
static LAST_INDEX: std::sync::Mutex<Option<CachedIndex>> = std::sync::Mutex::new(None);

impl Drop for PrivateActionAdmissionStore {
    fn drop(&mut self) {
        if self.cacheable {
            if let Ok(stamp) = log_stamp(&self.dir.join(ADMISSION_LOG)) {
                if let Ok(mut cache) = LAST_INDEX.lock() {
                    *cache = Some((self.dir.clone(), stamp, std::mem::take(&mut self.index)));
                }
            }
        }
    }
}

impl PrivateActionAdmissionStore {
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let dir = data_dir.join(ADMISSION_DIR);
        fs::create_dir_all(&dir)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join(ADMISSION_LOCK))?;
        lock_exclusive(&lock)?;
        let log = dir.join(ADMISSION_LOG);
        let stamp = log_stamp(&log)?;
        let cached = LAST_INDEX
            .lock()
            .ok()
            .and_then(|mut c| c.take())
            .filter(|(path, s, _)| path == &dir && *s == stamp);
        let mut store = Self {
            dir,
            index: Default::default(),
            cacheable: false,
            _lock: lock,
        };
        if let Some((_, _, index)) = cached {
            store.index = index;
        } else if stamp.is_some() {
            use std::io::{BufRead, BufReader, Read};
            let mut reader = BufReader::new(File::open(&log)?);
            let mut latest = BTreeMap::new();
            let mut good_len = 0;
            let mut line = Vec::new();
            loop {
                line.clear();
                // Includes both copies of the bounded request, JSON escaping,
                // certificate and receipt. Never allocate an entire log at once.
                let limit = MAX_LOCAL_JSON_FILE_BYTES;
                let n = (&mut reader).take(limit + 1).read_until(b'\n', &mut line)?;
                if n == 0 {
                    break;
                }
                if n as u64 > limit {
                    return Err(refused(
                        "private_action_record_limit",
                        "oversized journal record",
                    ));
                }
                if line.last() != Some(&b'\n') {
                    let file = OpenOptions::new().write(true).open(&log)?;
                    file.set_len(good_len)?;
                    file.sync_all()?;
                    break;
                }
                let record: PrivateActionRecord =
                    serde_json::from_slice(&line).map_err(|error| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            format!("private action admission log is corrupt: {error}"),
                        )
                    })?;
                // The bucket is journal-local metadata, never part of a public receipt.
                if record.domain.pool_id == postfiat_types::pq_payment::POOL_ID
                    && pending(record.state)
                {
                    #[derive(Deserialize)]
                    struct Bucket {
                        peer_bucket: Option<String>,
                    }
                    let bucket: Bucket = serde_json::from_slice(&line).map_err(invalid_data)?;
                    store.index.peer_by_intent.insert(
                        record.intent_id.clone(),
                        bucket
                            .peer_bucket
                            .unwrap_or_else(|| record.domain.session_scope.clone()),
                    );
                } else {
                    store.index.peer_by_intent.remove(&record.intent_id);
                }
                latest.insert(record.intent_id.clone(), (good_len, record));
                good_len += n as u64;
            }
            // The journal can predate this binary. Re-establish the public
            // bindings before a pending record can reserve or claim inclusion.
            let mut records: Vec<_> = latest.into_values().collect();
            records.sort_unstable_by_key(|(offset, _)| *offset);
            let mut genesis = None;
            for (_, record) in records {
                if pending(record.state)
                    && (record.domain.pool_id == postfiat_types::pq_payment::POOL_ID
                        || record.action_kind == "pq_payment_v1")
                {
                    if genesis.is_none() {
                        genesis = Some(NodeStore::new(data_dir).read_genesis()?);
                    }
                    if let Err(error) =
                        queued_batch(&record, genesis.as_ref().expect("recovery genesis"))
                    {
                        finish(
                            &mut store,
                            record,
                            refused_outcome(
                                "private_action_binding_mismatch".into(),
                                error.to_string(),
                            ),
                        )?;
                        // Publish the index only after all retained records load.
                        store.cacheable = false;
                        continue;
                    }
                }
                store.index(record);
            }
        }
        store.cacheable = true;
        Ok(store)
    }

    fn existing_pq(
        &self,
        reservation: &PqReservation,
        domain: &PrivateActionSubmitDomain,
    ) -> io::Result<Option<PrivateActionSubmitReport>> {
        if let Some(intent) = self.index.statements.get(&reservation.statement) {
            let owner = &self.index.records[intent];
            if &owner.domain != domain {
                return Err(refused(
                    "private_intent_conflict",
                    "statement belongs to another caller",
                ));
            }
            return Ok(Some(PrivateActionSubmitReport {
                schema: PRIVATE_ACTION_RECORD_SCHEMA.into(),
                existing: true,
                record: owner.clone(),
            }));
        }
        if reservation
            .keys
            .iter()
            .any(|k| self.index.conflicts.contains_key(k))
        {
            return Err(refused(
                "private_action_duplicate",
                "a serial, output or public sequence is already reserved",
            ));
        }
        Ok(None)
    }

    fn existing_submission(
        &self,
        request: &PrivateActionSubmitRequest,
        reservation: Option<&PqReservation>,
        batch_id: &str,
    ) -> io::Result<Option<PrivateActionSubmitReport>> {
        if let Some(keys) = reservation {
            if let Some(existing) = self.existing_pq(keys, &request.domain)? {
                return Ok(Some(existing));
            }
        }
        // The same bytes after abandonment reserve again under the same
        // intent; the indexes keep pointing at that intent and the abandoned
        // record stays in the log.
        let supersedes_abandoned = self.get(&request.intent_id).is_some_and(|existing| {
            existing.state == PrivateActionState::Abandoned
                && (reservation.is_none() || existing.domain == request.domain)
                && existing.action_json == request.action_json
        });
        let owned_by_this_intent = |intent: &str| {
            (supersedes_abandoned && intent == request.intent_id.as_str())
                || (reservation.is_some()
                    && self.get(intent).is_some_and(|r| {
                        r.state == PrivateActionState::Abandoned && r.domain == request.domain
                    }))
        };
        if let Some(existing) = self
            .get(&request.intent_id)
            .filter(|_| !supersedes_abandoned)
        {
            if existing.action_json == request.action_json && existing.domain == request.domain {
                return Ok(Some(PrivateActionSubmitReport {
                    schema: PRIVATE_ACTION_RECORD_SCHEMA.to_string(),
                    existing: true,
                    record: existing.clone(),
                }));
            }
            return Err(refused(
                "private_intent_conflict",
                "a different action is already reserved under this intent",
            ));
        }
        if self
            .intent_for_action_hash(&request.action_hash)
            .is_some_and(|intent| !owned_by_this_intent(intent))
        {
            return Err(refused(
                "private_action_duplicate",
                "this action is already reserved under another intent",
            ));
        }
        if self
            .intent_for_batch_id(batch_id)
            .is_some_and(|intent| !owned_by_this_intent(intent))
        {
            return Err(refused(
                "private_action_duplicate",
                "this canonical batch is already reserved under another intent",
            ));
        }
        Ok(None)
    }

    fn check_pending_capacity(&self, bytes: usize, peer: Option<&str>) -> io::Result<()> {
        if self.index.pending_bytes.saturating_add(bytes) > MAX_PENDING_BYTES {
            return Err(refused("private_action_queue_full", "pending byte limit"));
        }
        if let Some(peer) = peer {
            let pending = self
                .index
                .pq_pending_by_peer
                .get(peer)
                .copied()
                .unwrap_or_default();
            if pending.saturating_add(bytes) > MAX_PENDING_BYTES_PER_PEER {
                return Err(refused(
                    "private_action_queue_full",
                    "per-peer pending byte limit",
                ));
            }
        }
        Ok(())
    }

    fn index(&mut self, record: PrivateActionRecord) {
        let intent = &record.intent_id;
        if let Some(old) = self.index.records.get(intent).filter(|r| pending(r.state)) {
            let size = old.action_json.len() + old.batch_json.len();
            self.index.pending_bytes -= size;
            if let Some(peer) = self.index.peer_by_intent.get(intent) {
                let buckets = &mut self.index.pq_pending_by_peer;
                let count = buckets.get_mut(peer).expect("indexed pending peer");
                *count -= size;
                if *count == 0 {
                    buckets.remove(peer);
                }
            }
        }
        if pending(record.state) {
            let size = record.action_json.len() + record.batch_json.len();
            self.index.pending_bytes += size;
            if let Some(peer) = self.index.peer_by_intent.get(intent) {
                *self
                    .index
                    .pq_pending_by_peer
                    .entry(peer.to_owned())
                    .or_default() += size;
            }
        } else {
            self.index.peer_by_intent.remove(intent);
        }
        if let Some(old) = self.index.pq_reservations.remove(intent) {
            self.index.statements.remove(&old.statement);
            for key in old.keys {
                self.index.conflicts.remove(&key);
            }
        }
        if record.domain.pool_id == postfiat_types::pq_payment::POOL_ID
            && (pending(record.state) || record.state == PrivateActionState::Accepted)
        {
            if let Ok(ShieldedAction::PqPaymentV1(payment)) =
                decode_private_action(&record.action_json)
            {
                if let Ok(keys) = pq_reservation(&payment, &record.domain) {
                    self.index
                        .statements
                        .insert(keys.statement.clone(), intent.clone());
                    for key in &keys.keys {
                        self.index.conflicts.insert(key.clone(), intent.clone());
                    }
                    self.index.pq_reservations.insert(intent.clone(), keys);
                }
            }
        }
        if record
            .outcome
            .as_ref()
            .is_none_or(|o| o.code != "private_action_binding_mismatch")
        {
            self.index
                .by_action_hash
                .insert(record.action_hash.clone(), record.intent_id.clone());
            self.index
                .by_batch_id
                .insert(record.batch_id.clone(), record.intent_id.clone());
        }
        self.index.records.insert(record.intent_id.clone(), record);
    }

    pub fn get(&self, intent_id: &str) -> Option<&PrivateActionRecord> {
        self.index.records.get(intent_id)
    }

    pub fn intent_for_action_hash(&self, action_hash: &str) -> Option<&str> {
        self.index
            .by_action_hash
            .get(action_hash)
            .map(String::as_str)
    }

    pub fn intent_for_batch_id(&self, batch_id: &str) -> Option<&str> {
        self.index.by_batch_id.get(batch_id).map(String::as_str)
    }

    pub fn records(&self) -> impl Iterator<Item = &PrivateActionRecord> {
        self.index.records.values()
    }

    /// Every logged record for the intent, oldest first: the audit trail.
    pub fn history(&self, intent_id: &str) -> io::Result<Vec<PrivateActionRecord>> {
        let log = self.dir.join(ADMISSION_LOG);
        if !log.exists() {
            return Ok(Vec::new());
        }
        let mut history = Vec::new();
        for line in fs::read_to_string(log)?.lines() {
            if let Ok(record) = serde_json::from_str::<PrivateActionRecord>(line) {
                if record.intent_id == intent_id {
                    history.push(record);
                }
            }
        }
        Ok(history)
    }

    /// Appends the record and fsyncs before returning.
    pub fn write(&mut self, record: PrivateActionRecord) -> io::Result<()> {
        self.write_from_peer(record, None)
    }

    pub(super) fn write_from_peer(
        &mut self,
        record: PrivateActionRecord,
        peer: Option<&str>,
    ) -> io::Result<()> {
        #[derive(Serialize)]
        struct JournalRow<'a> {
            #[serde(flatten)]
            record: &'a PrivateActionRecord,
            #[serde(skip_serializing_if = "Option::is_none")]
            peer_bucket: Option<&'a str>,
        }
        let bucket = (record.domain.pool_id == postfiat_types::pq_payment::POOL_ID
            && pending(record.state))
        .then(|| {
            self.index
                .peer_by_intent
                .get(&record.intent_id)
                .cloned()
                .or_else(|| peer.map(peer_bucket))
                .unwrap_or_else(|| record.domain.session_scope.clone())
        });
        if pending(record.state)
            && !self
                .get(&record.intent_id)
                .is_some_and(|old| pending(old.state))
        {
            self.check_pending_capacity(
                record.action_json.len() + record.batch_json.len(),
                bucket.as_deref(),
            )?;
        }
        let mut line = serde_json::to_vec(&JournalRow {
            record: &record,
            peer_bucket: bucket.as_deref(),
        })
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        line.push(b'\n');
        let path = self.dir.join(ADMISSION_LOG);
        let created = !path.exists();
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        self.cacheable = false;
        file.write_all(&line)?;
        file.sync_data()?;
        if created {
            File::open(&self.dir)?.sync_all()?;
        }
        if let Some(bucket) = bucket {
            self.index
                .peer_by_intent
                .insert(record.intent_id.clone(), bucket);
        }
        self.index(record);
        self.cacheable = true;
        Ok(())
    }
}

fn lock_exclusive(file: &File) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        loop {
            // SAFETY: the descriptor stays open in the store for the whole
            // critical section; flock only reads the borrowed descriptor.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
                return Ok(());
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = file;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "private action admission requires Unix flock",
        ))
    }
}

struct FinalizedAdmissionState {
    genesis: Genesis,
    governance: GovernanceState,
    ledger: LedgerState,
    shielded: ShieldedState,
    bridge: BridgeState,
    ordered_batches: Vec<String>,
    tip_height: u64,
    /// The tip read before the state parts; a verdict is terminal only while
    /// it still holds (`admission_state_is_settled`).
    tip: ChainTipState,
}

fn read_finalized_admission_state(data_dir: &Path) -> io::Result<FinalizedAdmissionState> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?;
    Ok(FinalizedAdmissionState {
        governance: store.read_governance()?,
        ledger: read_fastpay_ledger(&store)?,
        shielded: store.read_shielded()?,
        bridge: store.read_bridge()?,
        ordered_batches: store.read_ordered_batches()?,
        tip_height: tip.height,
        tip,
        genesis,
    })
}

/// Whether a verdict taken against `state` may be terminal: the state files
/// are the committed tip's (their replicated root is the tip's root) and the
/// tip has not moved since `state` was read. A block commit writes the state
/// files before the ordered batch, the block record and the tip
/// (storage_commit.rs), so a read inside a commit sees state ahead of its tip.
fn admission_state_is_settled(
    data_dir: &Path,
    state: &FinalizedAdmissionState,
) -> io::Result<bool> {
    let store = NodeStore::new(data_dir);
    let root = lifecycle_queries::current_replicated_state_root(&store, &state.genesis)?;
    let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &state.genesis)?;
    Ok(root == state.tip.state_root
        && tip.height == state.tip.height
        && tip.block_hash == state.tip.block_hash
        && tip.state_root == state.tip.state_root)
}

fn pinned_pq_view(data_dir: &Path, state: &FinalizedAdmissionState) -> io::Result<bool> {
    Ok(lifecycle_queries::replicated_state_root_of_parts(
        &NodeStore::new(data_dir),
        &state.genesis,
        &state.governance,
        &state.ledger,
        &state.shielded,
        &state.bridge,
    )? == state.tip.state_root)
}

/// Runs the execution path's verification for the next height against the
/// finalized state. Returns the first rejection's own code and message.
fn verify_private_batch(
    state: &FinalizedAdmissionState,
    batch: &ShieldedActionBatch,
) -> io::Result<Result<(), (String, String)>> {
    let height = state
        .tip_height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?;
    let report = simulate_shielded_batch_against_state(
        &state.genesis,
        &state.governance,
        &state.ledger,
        &state.ordered_batches,
        &state.shielded,
        &state.bridge,
        height,
        batch,
    )?;
    if report.all_accepted {
        return Ok(Ok(()));
    }
    let rejection = report
        .receipts
        .iter()
        .find(|receipt| !receipt.accepted && receipt.code != "atomic_batch_aborted")
        .or_else(|| report.receipts.iter().find(|receipt| !receipt.accepted))
        .map(|receipt| (receipt.code.clone(), receipt.message.clone()))
        .unwrap_or_else(|| ("private_action_rejected".to_string(), String::new()));
    Ok(Err(rejection))
}

pub(super) fn check_pending_relayer(
    data_dir: &Path,
    sender: &str,
    sequence: u64,
) -> io::Result<()> {
    if !data_dir.join(ADMISSION_DIR).join(ADMISSION_LOG).exists() {
        return Ok(());
    }
    let journal = PrivateActionAdmissionStore::open(data_dir)?;
    for record in journal.records().filter(|r| pending(r.state)) {
        let action = decode_private_action(&record.action_json)?;
        if let Some((_, Some(fee))) = fee_schedule_v1::asset_metrics(&action) {
            if fee.fee_payer == sender && fee.sequence == sequence {
                return Err(refused("bad_sequence", "pending relayer sequence"));
            }
        }
    }
    Ok(())
}

/// Inspect public conflict keys before simulation and recheck under the
/// journal lock when reserving. No verification or block-wide quota here.
fn check_relayer_conflicts(
    data_dir: &Path,
    store: &PrivateActionAdmissionStore,
    ledger: &LedgerState,
    action: &ShieldedAction,
    v2: bool,
) -> io::Result<()> {
    fn keys(a: &ShieldedAction) -> io::Result<Vec<String>> {
        match a {
            ShieldedAction::ShieldedSwapV1(p) => {
                let swap: AssetOrchardSwapAction =
                    serde_json::from_str(&p.swap_json).map_err(invalid_data)?;
                Ok(swap.nullifiers.iter().map(|n| n.as_hex().into()).collect())
            }
            ShieldedAction::AssetOrchardPrivateEgressV1(p) => Ok(vec![p.nullifier.clone()]),
            ShieldedAction::AssetOrchardPrivatePrimaryIssueV1(p)
            | ShieldedAction::AssetOrchardPrivatePrimaryRedeemV1(p) => {
                Ok(vec![p.nullifier.clone()])
            }
            _ => Ok(vec![]),
        }
    }
    let Some((metrics, fee)) = fee_schedule_v1::asset_metrics_for_schedule(action, v2) else {
        return Ok(());
    };
    let fee = fee.ok_or_else(|| refused("missing_relayer_fee", "missing relayer"))?;
    let floor = postfiat_execution::fee_schedule_v1::minimum_fee_v1(&metrics)
        .ok_or_else(|| invalid_data("fee_overflow"))?;
    postfiat_mempool_dag::check_fee_v1(fee.relayer_fee_pft, floor, metrics.payload_bytes as usize)
        .map_err(invalid_data)?;
    if crate::admission_snapshot::admission_snapshot(&NodeStore::new(data_dir))?
        .has_sender_sequence(&fee.fee_payer, fee.sequence)
    {
        return Err(refused("bad_sequence", "pending transparent sequence"));
    }
    let nullifiers = keys(action)?;
    let mut total = fee.relayer_fee_pft;
    for record in store.records().filter(|r| pending(r.state)) {
        let other = decode_private_action(&record.action_json)?;
        if keys(&other)?.iter().any(|k| nullifiers.contains(k)) {
            return Err(refused("duplicate_nullifier", "pending private spend"));
        }
        if let Some((_, Some(prior))) = fee_schedule_v1::asset_metrics(&other) {
            if prior.fee_payer == fee.fee_payer {
                if prior.sequence == fee.sequence {
                    return Err(refused("bad_sequence", "pending relayer sequence"));
                }
                total = total
                    .checked_add(prior.relayer_fee_pft)
                    .ok_or_else(|| invalid_data("fee_overflow"))?;
            }
        }
    }
    if ledger
        .account(&fee.fee_payer)
        .is_none_or(|a| total > a.balance)
    {
        return Err(refused(
            "insufficient_funds",
            "pending relayer fees exceed balance",
        ));
    }
    Ok(())
}

fn peer_bucket(addr: &str) -> String {
    let ip = addr
        .parse::<std::net::SocketAddr>()
        .map(|s| s.ip())
        .or_else(|_| addr.parse::<std::net::IpAddr>());
    let normalized = ip
        .map(|ip| ip.to_canonical().to_string())
        .unwrap_or_else(|_| addr.to_owned());
    hash_hex("postfiat.private.queue.peer.v1", normalized.as_bytes())
}

pub fn private_action_submit(
    data_dir: &Path,
    request: &PrivateActionSubmitRequest,
) -> io::Result<PrivateActionSubmitReport> {
    private_action_submit_from_peer(data_dir, request, None)
}

pub fn private_action_submit_from_peer(
    data_dir: &Path,
    request: &PrivateActionSubmitRequest,
    peer: Option<&str>,
) -> io::Result<PrivateActionSubmitReport> {
    let _clock = crate::pq_payment_actions::begin_admission();
    if !is_lower_hex(&request.intent_id, 96) || !is_lower_hex(&request.action_hash, 96) {
        return Err(refused(
            "private_action_request_invalid",
            "intent_id and action_hash must be 96 lowercase hex characters",
        ));
    }
    if request.action_json.is_empty() || request.action_json.len() > PRIVATE_ACTION_MAX_JSON_BYTES {
        return Err(refused(
            "private_action_request_invalid",
            "action_json must be 1 to 1048576 bytes",
        ));
    }
    if !valid_scope(&request.domain.session_scope) {
        return Err(refused(
            "private_action_request_invalid",
            "session_scope must be 1 to 128 characters of [A-Za-z0-9._:-]",
        ));
    }
    let state = read_finalized_admission_state(data_dir)?;
    let domain = &request.domain;
    if domain.chain_id != state.genesis.chain_id
        || domain.genesis_hash != genesis_hash(&state.genesis)
        || domain.protocol_version != state.genesis.protocol_version
        || !matches!(
            domain.pool_id.as_str(),
            PRIVATE_ACTION_POOL_ID | postfiat_types::pq_payment::POOL_ID
        )
    {
        return Err(refused(
            "private_action_wrong_domain",
            "domain does not name this chain, genesis, protocol and pool",
        ));
    }
    if private_action_intent_id(&domain.intent_domain(), &request.action_json)? != request.intent_id
    {
        return Err(refused(
            "private_intent_mismatch",
            "intent_id is not the tasknode.private-intent.v1 hash of (domain, action_json)",
        ));
    }
    let action = decode_private_action(&request.action_json)?;
    if !public_pool_matches(&action, &domain.pool_id) {
        return Err(refused(
            "private_action_wrong_domain",
            "wrong pool for action",
        ));
    }
    if matches!(
        &action,
        ShieldedAction::AssetOrchardIngressV2(payload) if payload.commitment_opening.is_some()
    ) && postfiat_types::orchard_ingress_binding_v1_activation_height(
        &state.genesis,
        &state.governance,
    )
    .is_none()
    {
        return Err(refused(
            ASSET_ORCHARD_INGRESS_V2_COMMITMENT_OPENING_NOT_ACTIVE,
            "AssetOrchard ingress v2 commitment_opening is refused while orchard_ingress_binding_v1_activation_height is unset",
        ));
    }
    let action_hash = postfiat_types::private_action_hash(&action)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if action_hash != request.action_hash {
        return Err(refused(
            "private_action_hash_mismatch",
            "action_hash is not the canonical hash of the decoded action",
        ));
    }

    let reservation = match &action {
        ShieldedAction::PqPaymentV1(p) => Some(pq_reservation(p, domain)?),
        _ => None,
    };
    let (v1, v2) = fee_schedule_v1::active_versions(
        &state.genesis,
        &state.governance,
        state.tip_height.saturating_add(1),
    );
    let bucket = peer.map(peer_bucket);
    let action_kind = private_action_kind(&action).to_string();
    let batch =
        consensus_artifacts::build_atomic_shielded_action_batch(&state.genesis, vec![action])?;
    {
        let store = PrivateActionAdmissionStore::open(data_dir)?;
        if reservation.is_some() {
            // Returning an exact stored receipt creates no new reservation.
            if let Some(record) = store.get(&request.intent_id).filter(|r| {
                r.state != PrivateActionState::Abandoned
                    && r.domain == request.domain
                    && r.action_json == request.action_json
                    && r.action_hash == request.action_hash
            }) {
                return Ok(PrivateActionSubmitReport {
                    schema: PRIVATE_ACTION_RECORD_SCHEMA.into(),
                    existing: true,
                    record: record.clone(),
                });
            }
            let height = state
                .tip_height
                .checked_add(1)
                .ok_or_else(|| refused("height_overflow", "candidate height overflow"))?;
            consensus_artifacts::check_pq_candidate(
                &state.genesis,
                &state.governance,
                height,
                &batch,
                &state.shielded,
                &[],
            )?;
        }
        if let Some(existing) =
            store.existing_submission(request, reservation.as_ref(), &batch.batch_id)?
        {
            return Ok(existing);
        }
        if v1 {
            check_relayer_conflicts(data_dir, &store, &state.ledger, &batch.actions[0], v2)?;
            fee_schedule_v1::ADMISSION
                .lock()
                .unwrap()
                .check(&action_hash, bucket.as_deref())
                .map_err(invalid_data)?;
        }
    }
    if state.ordered_batches.contains(&batch.batch_id) {
        return Err(refused(
            "private_action_duplicate",
            "this canonical batch is already on chain",
        ));
    }
    // A batch that fails the pool checks is refused before its proofs are verified.
    let verdict = match pq_pool_state::precheck_batch(
        state.shielded.pq_pool_v1.as_ref(),
        &batch,
        state.tip_height.saturating_add(1),
    ) {
        Err(code) => Ok(Err((code.to_owned(), code.to_owned()))),
        Ok(()) => verify_private_batch(&state, &batch),
    };
    if v1 {
        let proof_failure = match &verdict {
            Ok(Err((code, _))) => matches!(
                code.as_str(),
                "invalid_split_proof"
                    | "asset_orchard_swap_proof_verification_failed"
                    | "asset_orchard_private_egress_proof_verification_failed"
                    | "shielded_funding_association_invalid"
                    | "pq_invalid_proof"
            ),
            Err(e) => e.to_string().contains("pq_invalid_proof"),
            _ => false,
        };
        if proof_failure {
            fee_schedule_v1::ADMISSION
                .lock()
                .unwrap()
                .penalize(action_hash, bucket);
        }
    }
    if reservation.is_some()
        && (!pinned_pq_view(data_dir, &state)?
            || read_chain_tip_or_reconstruct_for_genesis_read_only(
                &NodeStore::new(data_dir),
                &state.genesis,
            )? != state.tip)
    {
        return Err(refused(
            "private_action_stale_tip",
            "retry at the finalized tip",
        ));
    }
    if let Err((code, message)) = verdict? {
        return Err(refused(&code, message));
    }
    let batch_json = serde_json::to_string(&batch)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let record = PrivateActionRecord {
        schema: PRIVATE_ACTION_RECORD_SCHEMA.to_string(),
        intent_id: request.intent_id.clone(),
        domain: request.domain.clone(),
        action_hash: request.action_hash.clone(),
        action_kind,
        action_json: request.action_json.clone(),
        batch_id: batch.batch_id.clone(),
        batch_json,
        state: PrivateActionState::Queued,
        received_height: state.tip_height,
        dispatch_count: 0,
        outcome: None,
    };
    let mut store = PrivateActionAdmissionStore::open(data_dir)?;
    if let Some(existing) =
        store.existing_submission(request, reservation.as_ref(), &batch.batch_id)?
    {
        return Ok(existing);
    }
    if v1 {
        check_relayer_conflicts(data_dir, &store, &state.ledger, &batch.actions[0], v2)?;
    }
    if reservation.is_some() || v1 {
        let disk = NodeStore::new(data_dir);
        let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(&disk, &state.genesis)?;
        if tip != state.tip {
            return Err(refused(
                "private_action_stale_tip",
                "retry at the finalized tip",
            ));
        }
    }
    if reservation.is_some() {
        let quota = consensus_artifacts::quota_at(
            &state.genesis,
            &state.governance,
            state.tip_height.saturating_add(1),
        )?;
        let policy = crate::lifecycle_queries::pq_runtime_policy(
            quota,
            consensus_artifacts::active_pq(
                &state.genesis,
                &state.governance,
                state.tip_height.saturating_add(1),
                &batch,
            ),
        )
        .map_err(crate::consensus_artifacts::invalid_data)?;
        if std::time::Instant::now() >= crate::pq_payment_actions::admission_deadline(&policy) {
            return Err(refused(
                "pq_admission_timeout",
                "admission deadline elapsed",
            ));
        }
    }
    store.write_from_peer(record.clone(), peer)?;
    Ok(PrivateActionSubmitReport {
        schema: PRIVATE_ACTION_RECORD_SCHEMA.to_string(),
        existing: false,
        record,
    })
}

/// The committed block carrying `batch_id`, with its receipts.
pub fn private_action_chain_inclusion(
    data_dir: &Path,
    batch_id: &str,
) -> io::Result<Option<(PrivateActionInclusion, Vec<Receipt>)>> {
    let store = NodeStore::new(data_dir);
    let blocks = store.read_blocks()?;
    let Some(block) = blocks
        .blocks
        .iter()
        .rev()
        .find(|block| block.header.batch_id == batch_id)
    else {
        return Ok(None);
    };
    let receipts = store
        .read_receipts()?
        .into_iter()
        .filter(|receipt| block.receipt_ids.contains(&receipt.tx_id))
        .collect::<Vec<_>>();
    let to_value = |value: serde_json::Result<serde_json::Value>| {
        value.map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    };
    Ok(Some((
        PrivateActionInclusion {
            height: block.header.height,
            block_hash: block.header.block_hash.clone(),
            state_root: block.header.state_root.clone(),
            receipt_ids: block.receipt_ids.clone(),
            certificate_id: block.header.certificate_id.clone(),
            certificate: to_value(serde_json::to_value(&block.header.certificate))?,
            certificate_json: serde_json::to_string(&block.header.certificate)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            consensus_v2_commit: to_value(serde_json::to_value(&block.header.consensus_v2_commit))?,
        },
        receipts,
    )))
}

fn included_outcome(
    inclusion: PrivateActionInclusion,
    receipts: &[Receipt],
) -> PrivateActionOutcome {
    let accepted = !receipts.is_empty() && receipts.iter().all(|receipt| receipt.accepted);
    let first_rejected = receipts.iter().find(|receipt| !receipt.accepted);
    PrivateActionOutcome {
        accepted,
        code: first_rejected
            .or_else(|| receipts.first())
            .map(|receipt| receipt.code.clone())
            .unwrap_or_else(|| "included".to_string()),
        message: first_rejected
            .map(|receipt| receipt.message.clone())
            .unwrap_or_default(),
        fee_charged: receipts.iter().map(|receipt| receipt.fee_charged).sum(),
        state_effects: "applied".to_string(),
        inclusion: Some(inclusion),
    }
}

pub fn private_action_receipt(
    data_dir: &Path,
    intent_id: &str,
) -> io::Result<PrivateActionReceiptReport> {
    if !is_lower_hex(intent_id, 96) {
        return Err(refused(
            "private_action_request_invalid",
            "intent_id must be 96 lowercase hex characters",
        ));
    }
    let store = PrivateActionAdmissionStore::open(data_dir)?;
    let Some(record) = store.get(intent_id).cloned() else {
        return Ok(PrivateActionReceiptReport {
            schema: PRIVATE_ACTION_RECEIPT_SCHEMA.to_string(),
            intent_id: intent_id.to_string(),
            state: "pending_unknown".to_string(),
            record: None,
            contract_receipt: None,
        });
    };
    drop(store);
    let mut record = record;
    // Read-only: the chain is authoritative for an included batch even before
    // the round service records it or if a reservation was previously released.
    if record.outcome.is_none() || record.state == PrivateActionState::Abandoned {
        if let Some((inclusion, receipts)) =
            private_action_chain_inclusion(data_dir, &record.batch_id)?
        {
            let outcome = included_outcome(inclusion, &receipts);
            record.state = if outcome.accepted {
                PrivateActionState::Accepted
            } else {
                PrivateActionState::Rejected
            };
            record.outcome = Some(outcome);
        }
    }
    Ok(PrivateActionReceiptReport {
        schema: PRIVATE_ACTION_RECEIPT_SCHEMA.to_string(),
        intent_id: intent_id.to_string(),
        state: serde_json::to_value(record.state)
            .ok()
            .and_then(|value| value.as_str().map(str::to_string))
            .unwrap_or_default(),
        contract_receipt: Some(contract_receipt(&record)),
        record: Some(record),
    })
}

/// What one dispatch of the reserved batch produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivateActionDispatch {
    /// The round finished; the outcome is read from the chain by batch id.
    Finished,
    /// This node is not the proposer for the next height; the record stays queued.
    NotProposer,
    /// The round refused the batch with a code; nothing was committed.
    Refused { code: String, message: String },
    /// The round failed without a known result.
    Failed { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionServiceStep {
    pub intent_id: String,
    pub batch_id: String,
    pub from: PrivateActionState,
    pub to: PrivateActionState,
    pub code: String,
}

fn queued_batch(
    record: &PrivateActionRecord,
    genesis: &Genesis,
) -> io::Result<ShieldedActionBatch> {
    let domain = &record.domain;
    if record.action_json.len() > PRIVATE_ACTION_MAX_JSON_BYTES
        || record.batch_json.len() > PRIVATE_ACTION_MAX_JSON_BYTES
        || domain.chain_id != genesis.chain_id
        || domain.genesis_hash != genesis_hash(genesis)
        || domain.protocol_version != genesis.protocol_version
        || !valid_scope(&domain.session_scope)
        || record.schema != PRIVATE_ACTION_RECORD_SCHEMA
    {
        return Err(refused(
            "private_action_wrong_domain",
            "queued record does not match this chain or caller",
        ));
    }
    let action = decode_private_action(&record.action_json)?;
    if !public_pool_matches(&action, &domain.pool_id)
        || private_action_kind(&action) != record.action_kind
        || private_action_intent_id(&domain.intent_domain(), &record.action_json)?
            != record.intent_id
        || private_action_hash_for_json(&record.action_json)? != record.action_hash
    {
        return Err(refused(
            "private_action_binding_mismatch",
            "queued action binding changed",
        ));
    }
    let batch = consensus_artifacts::build_atomic_shielded_action_batch(genesis, vec![action])?;
    if batch.batch_id != record.batch_id
        || serde_json::to_string(&batch).map_err(invalid_data)? != record.batch_json
    {
        return Err(refused(
            "private_action_binding_mismatch",
            "queued batch binding changed",
        ));
    }
    Ok(batch)
}

// Read the durable non-PQ action without expanding the public submission
// allowlist. PQ payments do not use payer-sequence release.
fn reserved_payer(action_json: &str) -> Option<(String, u64)> {
    use ShieldedAction::*;
    let action = serde_json::from_str::<ShieldedAction>(action_json).ok()?;
    match action {
        PqPaymentV1(_) => None,
        AssetOrchardIngressV2(p) => {
            let tx = p.burn_transaction.unsigned;
            Some((tx.source, tx.sequence))
        }
        _ => {
            let fee = fee_schedule_v1::asset_metrics(&action)?.1?;
            Some((fee.fee_payer.clone(), fee.sequence))
        }
    }
}

fn queue_expiry_reason(pq: bool) -> (&'static str, &'static str) {
    let code = if pq {
        "pq_queue_expired"
    } else {
        "private_action_queue_expired"
    };
    (code, "queue lifetime elapsed")
}

// Share one committed view across ambiguous attempts in this service pass.
// Expiry needs only the tip. Read the block ledger (without speculative
// effects) only for payers, and check its root only for a consumed sequence.
struct UnknownView {
    genesis: Genesis,
    tip: ChainTipState,
    ledger: Option<std::sync::Arc<LedgerState>>,
    pinned: Option<bool>,
}

impl UnknownView {
    fn read(disk: &NodeStore) -> io::Result<Self> {
        let genesis = disk.read_genesis()?;
        let tip = read_chain_tip_or_reconstruct_for_genesis_read_only(disk, &genesis)?;
        Ok(Self {
            genesis,
            tip,
            ledger: None,
            pinned: None,
        })
    }

    fn release_reason(
        &mut self,
        disk: &NodeStore,
        record: &PrivateActionRecord,
    ) -> io::Result<Option<(&'static str, &'static str)>> {
        // The inclusion scan cannot rule out a batch in pruned history.
        if self.tip.history_base_height > record.received_height {
            return Ok(None);
        }
        let pq = record.domain.pool_id == postfiat_types::pq_payment::POOL_ID;
        if self.tip.height.saturating_sub(record.received_height) >= QUEUE_LIFETIME_BLOCKS {
            return Ok(Some(queue_expiry_reason(pq)));
        }
        if pq {
            return Ok(None);
        }
        let Some((payer, sequence)) = reserved_payer(&record.action_json) else {
            return Ok(None);
        };
        let ledger = match &self.ledger {
            Some(ledger) => ledger,
            None => self.ledger.insert(disk.read_block_ledger()?),
        };
        // The ledger stores the last consumed sequence. During a commit it
        // can already contain this batch's debit before the block is visible.
        if ledger.account(&payer).is_none_or(|a| a.sequence < sequence) {
            return Ok(None);
        }
        let pinned = match self.pinned {
            Some(pinned) => pinned,
            None => {
                let matched = match lifecycle_queries::replicated_state_root_of_parts(
                    disk,
                    &self.genesis,
                    &disk.read_governance()?,
                    ledger,
                    &disk.read_shielded()?,
                    &disk.read_bridge()?,
                ) {
                    Ok(root) => root == self.tip.state_root,
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => false,
                    Err(error) => return Err(error),
                };
                *self.pinned.insert(matched)
            }
        };
        Ok(pinned.then_some((
            "private_action_sequence_consumed",
            "payer sequence already consumed on chain",
        )))
    }
}

/// One pass of the round service.
///
/// 1. Settle included batches from their receipts. An interrupted `dispatched`
///    record becomes `unknown` and is never dispatched again.
/// 2. Release unincluded `unknown` reservations after 64 blocks or, for non-PQ
///    actions, when the committed ledger shows the payer sequence was consumed.
/// 3. Process the oldest `queued` record with retained history since receipt.
///    The same 64-block lifetime applies. A failed verification at a settled
///    tip is a final rejection. If this node is the proposer, persist
///    `dispatched` before handing the exact verified batch to `dispatch`.
pub fn private_action_service_step<P, D>(
    data_dir: &Path,
    mut is_local_proposer: P,
    mut dispatch: D,
) -> io::Result<Vec<PrivateActionServiceStep>>
where
    P: FnMut(u64) -> io::Result<bool>,
    D: FnMut(&PrivateActionRecord, &ShieldedActionBatch) -> PrivateActionDispatch,
{
    let mut steps = Vec::new();
    let mut store = PrivateActionAdmissionStore::open(data_dir)?;
    // A concurrent pass must not mistake a live round for a crashed
    // dispatcher. This lease is independent of the short reservation lock.
    let lease = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(store.dir.join("dispatch.lock"))?;
    match lease.try_lock() {
        Ok(()) => (),
        Err(std::fs::TryLockError::WouldBlock) => return Ok(steps),
        Err(std::fs::TryLockError::Error(e)) => return Err(e),
    }
    let pending = store
        .records()
        .filter(|record| {
            matches!(
                record.state,
                PrivateActionState::Queued
                    | PrivateActionState::Dispatched
                    | PrivateActionState::Unknown
            )
        })
        .cloned()
        .collect::<Vec<_>>();
    let mut queued = Vec::new();
    let disk = NodeStore::new(data_dir);
    let mut unknown_view = None;
    for record in pending {
        if let Some((inclusion, receipts)) =
            private_action_chain_inclusion(data_dir, &record.batch_id)?
        {
            steps.push(finish(
                &mut store,
                record,
                included_outcome(inclusion, &receipts),
            )?);
            continue;
        }
        // Never redispatch an ambiguous attempt. Inclusion wins even if
        // the batch itself consumed the sequence or landed at expiry.
        if record.state == PrivateActionState::Unknown {
            let view = match &mut unknown_view {
                Some(view) => view,
                None => unknown_view.insert(UnknownView::read(&disk)?),
            };
            if let Some(reason) = view.release_reason(&disk, &record)? {
                steps.extend(release_reservation(
                    &mut store,
                    record,
                    reason,
                    &disk,
                    &view.genesis,
                    &view.tip,
                )?);
            }
            continue;
        }
        if record.state == PrivateActionState::Dispatched {
            let mut updated = record.clone();
            updated.state = PrivateActionState::Unknown;
            store.write(updated)?;
            steps.push(PrivateActionServiceStep {
                intent_id: record.intent_id,
                batch_id: record.batch_id,
                from: PrivateActionState::Dispatched,
                to: PrivateActionState::Unknown,
                code: "private_action_dispatch_interrupted".to_string(),
            });
            continue;
        }
        queued.push(record);
    }
    if queued.is_empty() {
        return Ok(steps);
    }
    drop(store);
    let state = read_finalized_admission_state(data_dir)?;
    // An older record whose inclusion history was pruned must neither be
    // dispatched nor prevent other queued records from making progress.
    let Some(record) = queued
        .into_iter()
        .filter(|record| state.tip.history_base_height <= record.received_height)
        .min_by_key(|record| record.received_height)
    else {
        return Ok(steps);
    };
    let batch = queued_batch(&record, &state.genesis);
    let verdict = match &batch {
        Ok(batch) => verify_private_batch(&state, batch),
        Err(error) => Ok(Err((
            "private_action_binding_mismatch".into(),
            error.to_string(),
        ))),
    };
    let pq = record.domain.pool_id == postfiat_types::pq_payment::POOL_ID;
    let pinned = !pq || pinned_pq_view(data_dir, &state)?;
    let mut store = PrivateActionAdmissionStore::open(data_dir)?;
    if store.get(&record.intent_id) != Some(&record) {
        return Ok(steps);
    }
    let next_height = state
        .tip_height
        .checked_add(1)
        .ok_or_else(|| refused("height_overflow", "candidate height overflow"))?;
    if pq
        && (!pinned
            || read_chain_tip_or_reconstruct_for_genesis_read_only(&disk, &state.genesis)?
                != state.tip)
    {
        return Ok(steps);
    }
    let release = if next_height.saturating_sub(record.received_height) > QUEUE_LIFETIME_BLOCKS {
        Some(queue_expiry_reason(pq))
    } else if verdict
        .as_ref()
        .is_err_and(|e| e.to_string() == "pq_settlement_inactive")
    {
        Some(("pq_settlement_inactive", "resubmit after activation"))
    } else if verdict
        .as_ref()
        .is_err_and(|e| e.to_string() == "pq_exit_frozen")
    {
        Some((
            "pq_exit_frozen",
            "resubmit after emergency exit freeze expires",
        ))
    } else {
        None
    };
    if let Some(reason) = release {
        steps.extend(release_reservation(
            &mut store,
            record,
            reason,
            &disk,
            &state.genesis,
            &state.tip,
        )?);
        return Ok(steps);
    }
    let verified = match verdict {
        Err(e) => Err(("private_action_verification_failed".into(), e.to_string())),
        Ok(value) => value,
    };
    if let Err((code, message)) = verified {
        // A batch a block commit is including fails against state that already
        // holds its effects. Settle it from the chain if it is there; record a
        // terminal rejection only against a settled tip, otherwise leave the
        // record queued for the next pass.
        if let Some((inclusion, receipts)) =
            private_action_chain_inclusion(data_dir, &record.batch_id)?
        {
            steps.push(finish(
                &mut store,
                record,
                included_outcome(inclusion, &receipts),
            )?);
            return Ok(steps);
        }
        if !admission_state_is_settled(data_dir, &state)? {
            return Ok(steps);
        }
        let outcome = refused_outcome(code, message);
        steps.push(finish(&mut store, record, outcome)?);
        return Ok(steps);
    }
    let batch = batch?;
    if !is_local_proposer(next_height)? {
        return Ok(steps);
    }
    let mut dispatched = record.clone();
    dispatched.state = PrivateActionState::Dispatched;
    dispatched.dispatch_count = dispatched.dispatch_count.saturating_add(1);
    store.write(dispatched.clone())?;
    // The round runs outside the admission lock; the durable `dispatched`
    // state keeps any other pass from dispatching this record again.
    drop(store);
    let result = dispatch(&dispatched, &batch);
    let mut store = PrivateActionAdmissionStore::open(data_dir)?;
    let included = private_action_chain_inclusion(data_dir, &dispatched.batch_id)?;
    let step = match (included, result) {
        (Some((inclusion, receipts)), _) => finish(
            &mut store,
            dispatched,
            included_outcome(inclusion, &receipts),
        )?,
        (None, PrivateActionDispatch::Refused { code, message }) => {
            finish(&mut store, dispatched, refused_outcome(code, message))?
        }
        (None, PrivateActionDispatch::NotProposer) => {
            let mut queued = dispatched.clone();
            queued.state = PrivateActionState::Queued;
            store.write(queued)?;
            PrivateActionServiceStep {
                intent_id: dispatched.intent_id,
                batch_id: dispatched.batch_id,
                from: PrivateActionState::Dispatched,
                to: PrivateActionState::Queued,
                code: "private_action_not_proposer".to_string(),
            }
        }
        (None, PrivateActionDispatch::Finished | PrivateActionDispatch::Failed { .. }) => {
            let mut unknown = dispatched.clone();
            unknown.state = PrivateActionState::Unknown;
            store.write(unknown)?;
            PrivateActionServiceStep {
                intent_id: dispatched.intent_id,
                batch_id: dispatched.batch_id,
                from: PrivateActionState::Dispatched,
                to: PrivateActionState::Unknown,
                code: "private_action_result_unknown".to_string(),
            }
        }
    };
    steps.push(step);
    Ok(steps)
}

#[cfg(test)]
type BeforeRelease = fn(&Path, &PrivateActionRecord);
#[cfg(test)]
thread_local! {
    pub(super) static BEFORE_RELEASE_LOCK: std::cell::Cell<Option<BeforeRelease>> =
        const { std::cell::Cell::new(None) };
}

fn release_reservation(
    store: &mut PrivateActionAdmissionStore,
    mut record: PrivateActionRecord,
    (code, message): (&str, &str),
    disk: &NodeStore,
    genesis: &Genesis,
    tip: &ChainTipState,
) -> io::Result<Option<PrivateActionServiceStep>> {
    #[cfg(test)]
    if let Some(hook) = BEFORE_RELEASE_LOCK.take() {
        hook(disk.data_dir(), &record);
    }
    // A commit may publish the block before the tip. Check inclusion first
    // and hold the commit lock through the admission log write.
    let _lease = disk.transactional_store_lease()?;
    let _commit_lock = disk.lock_ordered_commit()?;
    if let Some((inclusion, receipts)) =
        private_action_chain_inclusion(disk.data_dir(), &record.batch_id)?
    {
        return finish(store, record, included_outcome(inclusion, &receipts)).map(Some);
    }
    if read_chain_tip_or_reconstruct_for_genesis_read_only(disk, genesis)? != *tip {
        return Ok(None);
    }
    let step = PrivateActionServiceStep {
        intent_id: record.intent_id.clone(),
        batch_id: record.batch_id.clone(),
        from: record.state,
        to: PrivateActionState::Abandoned,
        code: code.into(),
    };
    record.state = step.to;
    record.outcome = Some(refused_outcome(code.into(), message.into()));
    store.write(record)?;
    Ok(Some(step))
}

fn refused_outcome(code: String, message: String) -> PrivateActionOutcome {
    PrivateActionOutcome {
        accepted: false,
        code,
        message,
        fee_charged: 0,
        state_effects: "none".to_string(),
        inclusion: None,
    }
}

fn finish(
    store: &mut PrivateActionAdmissionStore,
    record: PrivateActionRecord,
    outcome: PrivateActionOutcome,
) -> io::Result<PrivateActionServiceStep> {
    let from = record.state;
    let mut updated = record;
    updated.state = if outcome.accepted {
        PrivateActionState::Accepted
    } else {
        PrivateActionState::Rejected
    };
    let step = PrivateActionServiceStep {
        intent_id: updated.intent_id.clone(),
        batch_id: updated.batch_id.clone(),
        from,
        to: updated.state,
        code: outcome.code.clone(),
    };
    updated.outcome = Some(outcome);
    store.write(updated)?;
    Ok(step)
}

pub const PRIVATE_ACTION_RESOLVE_SCHEMA: &str = "postfiat.private_action_resolve.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrivateActionResolveReport {
    pub schema: String,
    pub intent_id: String,
    /// `settled` (from the chain), `unchanged` or `abandoned`.
    pub action: String,
    pub record: PrivateActionRecord,
    /// Every logged record for the intent, oldest first.
    pub history: Vec<PrivateActionRecord>,
}

/// The operator rule for a stuck record. Without `abandon_reason`, settles
/// the record from the chain if its batch is there and otherwise changes
/// nothing. With it, marks a `queued` or `unknown` record `abandoned` only if
/// the batch is not on chain. A durable dispatched record cannot be abandoned.
pub fn private_action_resolve(
    data_dir: &Path,
    intent_id: &str,
    abandon_reason: Option<&str>,
    now_unix: u64,
) -> io::Result<PrivateActionResolveReport> {
    let mut store = PrivateActionAdmissionStore::open(data_dir)?;
    let record = store.get(intent_id).cloned().ok_or_else(|| {
        refused(
            "private_action_unknown_intent",
            "this node holds no admission record for the intent",
        )
    })?;
    let on_chain = private_action_chain_inclusion(data_dir, &record.batch_id)?;
    let (action, record) = match abandon_reason {
        None => match on_chain {
            Some((inclusion, receipts))
                if !matches!(
                    record.state,
                    PrivateActionState::Accepted | PrivateActionState::Rejected
                ) =>
            {
                finish(&mut store, record, included_outcome(inclusion, &receipts))?;
                let settled = store.get(intent_id).cloned().expect("settled record");
                ("settled", settled)
            }
            _ => ("unchanged", record),
        },
        Some(reason) => {
            let reason = reason.trim();
            if reason.is_empty() {
                return Err(refused(
                    "private_action_request_invalid",
                    "--abandon needs a non-empty --reason",
                ));
            }
            if on_chain.is_some() {
                return Err(refused(
                    "private_action_on_chain",
                    "the batch is on chain; resolve without --abandon to settle the record",
                ));
            }
            match record.state {
                PrivateActionState::Queued | PrivateActionState::Unknown => {}
                PrivateActionState::Dispatched => {
                    return Err(refused(
                        "private_action_round_in_flight",
                        "the record is dispatched; let the round service settle it first",
                    ))
                }
                _ => {
                    return Err(refused(
                        "private_action_final",
                        "the record is already accepted, rejected or abandoned",
                    ))
                }
            }
            let mut abandoned = record;
            abandoned.state = PrivateActionState::Abandoned;
            abandoned.outcome = Some(PrivateActionOutcome {
                accepted: false,
                code: "private_action_abandoned".to_string(),
                message: format!("abandoned by the operator at unix {now_unix}: {reason}"),
                fee_charged: 0,
                state_effects: "none".to_string(),
                inclusion: None,
            });
            store.write(abandoned.clone())?;
            ("abandoned", abandoned)
        }
    };
    Ok(PrivateActionResolveReport {
        schema: PRIVATE_ACTION_RESOLVE_SCHEMA.to_string(),
        intent_id: intent_id.to_string(),
        action: action.to_string(),
        history: store.history(intent_id)?,
        record,
    })
}
