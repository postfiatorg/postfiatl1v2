//! The validator block loop: founder decisions 2 and 3 of the network-scaling
//! milestone (big_milestone/pillars/11-network-scaling-and-expanded-testing.md).
//!
//! Every validator runs this loop next to its transport service
//! (`transport-validator-node`). No outside coordinator is involved:
//!
//! * Transactions. A signed transaction may be submitted to any validator. The
//!   validator that admitted it pushes it, in mempool order, to every peer over
//!   the validator transport (`validator_loop_tx_share`). Every validator then
//!   holds it, so whichever validator is proposer can include it, including the
//!   proposer of a later view after a dead one.
//! * Blocks. When this validator is the proposer for (height, view) and
//!   transactions are waiting, it builds one block with up to
//!   `--max-block-transactions` of them and runs the existing certified round.
//!   When nothing has been finalised for the heartbeat interval it proposes an
//!   empty heartbeat block.
//! * View change. A validator that expects a block (transactions waiting, a
//!   heartbeat due, or a view above 0) and sees none finalised within the view
//!   timeout signs a consensus-v2 timeout vote for (height, view) with the
//!   existing durable safety rules and sends it to every peer
//!   (`validator_loop_timeout`). Any validator holding a quorum of timeout votes
//!   for one (height, view) aggregates the timeout certificate, moves to view + 1
//!   and sends the certificate on. The proposer of view + 1 proposes with it.
//!   The view timeout doubles with each view: `view_timeout(v) =
//!   min(base * 2^min(v, 16), max)`.
//!
//! The consensus rules (prepare/precommit, durable locks, timeout
//! certificates) are untouched: this module only decides when to call them.

use super::*;
use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::OnceLock;

/// Folder under the data directory that holds the loop's artifacts, its
/// heartbeat file and its event log.
pub(crate) const VALIDATOR_LOOP_DIR: &str = "validator-loop";
const VALIDATOR_LOOP_HEARTBEAT_FILE: &str = "heartbeat.json";
const VALIDATOR_LOOP_EVENTS_FILE: &str = "events.jsonl";
/// Decision 3: an empty heartbeat block after five idle minutes.
pub(crate) const DEFAULT_HEARTBEAT_INTERVAL_MS: u64 = 300_000;
/// View-0 timeout. Must be well above one certified round (live rounds took
/// 6.7 to 21.1 s on 28 November); it doubles with each further view.
pub(crate) const DEFAULT_VIEW_TIMEOUT_MS: u64 = 30_000;
pub(crate) const DEFAULT_MAX_VIEW_TIMEOUT_MS: u64 = 300_000;
const DEFAULT_LOOP_POLL_MS: u64 = 100;
const DEFAULT_LOOP_ROUND_TIMEOUT_MS: u64 = 15_000;
/// Connections one `transport-validator-serve` pass accepts before the node
/// command starts the next pass (the serve keeps one join handle per
/// connection).
const DEFAULT_NODE_SERVE_CONNECTIONS_PER_PASS: usize = 100_000;
/// The heartbeat file is rewritten at least this often while the loop runs.
const HEARTBEAT_FILE_REFRESH_MS: u64 = 1_000;
/// rpc-serve treats the loop as running while its heartbeat file is younger
/// than this. It is above one certified round, during which the loop does
/// not refresh the file.
const VALIDATOR_LOOP_STALE_AFTER_MS: u64 = 60_000;
/// How long a finality RPC waits for the loop to finalise its transaction,
/// unless `POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS` sets another value.
const VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS: u64 = 120_000;
const VALIDATOR_LOOP_RPC_FINALITY_WAIT_ENV: &str = "POSTFIAT_VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS";

fn validator_loop_rpc_finality_wait_ms() -> u64 {
    std::env::var(VALIDATOR_LOOP_RPC_FINALITY_WAIT_ENV)
        .ok()
        .and_then(|value| value.trim().parse::<u64>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(VALIDATOR_LOOP_RPC_FINALITY_WAIT_MS)
}
const VALIDATOR_LOOP_RPC_FINALITY_POLL_MS: u64 = 50;
/// Upper bound on the views of one height whose timeout votes are held.
const MAX_TIMEOUT_VIEWS_HELD: usize = 64;
const MAX_HELD_CERTIFICATES: usize = 16;
/// Mempool entries per share message (the mempool itself holds at most 1,024).
const MAX_SHARE_ENTRIES_PER_MESSAGE: usize = 256;
const SHARE_QUEUE_DEPTH: usize = 64;
/// Share messages held for the admission thread (each at most
/// `MAX_SHARE_ENTRIES_PER_MESSAGE` entries).
const SHARED_ENTRY_QUEUE_DEPTH: usize = 256;
const MAX_REPROPOSAL_REQUEST_FILES_SCANNED: usize = 512;

const VALIDATOR_LOOP_TX_SHARE_SCHEMA: &str = "postfiat-validator-loop-tx-share-v1";
const VALIDATOR_LOOP_TIMEOUT_SCHEMA: &str = "postfiat-validator-loop-timeout-v1";
const VALIDATOR_LOOP_ACK_SCHEMA: &str = "postfiat-validator-loop-ack-v1";
const VALIDATOR_LOOP_TX_SHARE_TOPIC: &str = "validator_loop_tx_share";
const VALIDATOR_LOOP_TIMEOUT_TOPIC: &str = "validator_loop_timeout";

#[derive(Debug, Clone)]
pub(crate) struct ValidatorLoopConfig {
    pub(crate) data_dir: PathBuf,
    pub(crate) topology_file: PathBuf,
    pub(crate) key_file: PathBuf,
    /// The transport service's vote directory: re-proposals look up batches
    /// this validator was asked to vote on there.
    pub(crate) vote_dir: PathBuf,
    pub(crate) heartbeat_interval_ms: u64,
    pub(crate) view_timeout_ms: u64,
    pub(crate) max_view_timeout_ms: u64,
    pub(crate) poll_ms: u64,
    pub(crate) max_block_transactions: usize,
    pub(crate) round_timeout_ms: u64,
    pub(crate) send_retries: usize,
    pub(crate) retry_backoff_ms: u64,
    pub(crate) quorum_early_full_propagation: bool,
}

impl ValidatorLoopConfig {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if self.heartbeat_interval_ms == 0 {
            return Err("--heartbeat-ms must be positive".to_string());
        }
        if self.view_timeout_ms == 0 {
            return Err("--view-timeout-ms must be positive".to_string());
        }
        if self.max_view_timeout_ms < self.view_timeout_ms {
            return Err("--max-view-timeout-ms must be at least --view-timeout-ms".to_string());
        }
        if self.poll_ms == 0 {
            return Err("--poll-ms must be positive".to_string());
        }
        if self.max_block_transactions == 0
            || self.max_block_transactions > postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS
        {
            return Err(format!(
                "--max-block-transactions must be in 1..={}",
                postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS
            ));
        }
        if self.send_retries > MAX_TRANSPORT_SEND_RETRIES {
            return Err(format!(
                "--send-retries must be <= {MAX_TRANSPORT_SEND_RETRIES}"
            ));
        }
        Ok(())
    }
}

/// The view timeout rule: `base * 2^min(view, 16)`, capped at `max`.
pub(crate) fn validator_loop_view_timeout_ms(base: u64, max: u64, view: u64) -> u64 {
    let shift = view.min(16) as u32;
    base.saturating_mul(1u64 << shift).min(max.max(base))
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis().min(u128::from(u64::MAX)) as u64)
        .unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Inbox shared by the transport service threads and the loop thread.
// ---------------------------------------------------------------------------

#[derive(Default)]
struct ValidatorLoopInbox {
    /// Timeout votes received from peers, not yet verified.
    timeout_votes: Mutex<Vec<BlockTimeoutVoteFile>>,
    /// Timeout certificates received from peers, not yet verified.
    certificates: Mutex<Vec<BlockTimeoutCertificateFile>>,
    /// Transactions peers already pushed here; the loop does not push them on.
    received_tx_ids: Mutex<BTreeSet<String>>,
    /// Shared transactions waiting for the admission thread, in arrival
    /// order. The transport service only queues them: admission can take
    /// seconds and must not hold a connection slot block votes need.
    shared_entries: Mutex<std::collections::VecDeque<postfiat_types::MempoolState>>,
    shared_entries_ready: Condvar,
}

/// Keyed by data directory: test networks run several validators in one
/// process.
fn inbox_registry() -> &'static Mutex<BTreeMap<PathBuf, Arc<ValidatorLoopInbox>>> {
    static REGISTRY: OnceLock<Mutex<BTreeMap<PathBuf, Arc<ValidatorLoopInbox>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn inbox_key(data_dir: &Path) -> PathBuf {
    std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())
}

fn register_inbox(data_dir: &Path) -> Result<Arc<ValidatorLoopInbox>, String> {
    let inbox = Arc::new(ValidatorLoopInbox::default());
    inbox_registry()
        .lock()
        .map_err(|_| "validator loop inbox registry poisoned".to_string())?
        .insert(inbox_key(data_dir), Arc::clone(&inbox));
    Ok(inbox)
}

fn unregister_inbox(data_dir: &Path) {
    if let Ok(mut registry) = inbox_registry().lock() {
        registry.remove(&inbox_key(data_dir));
    }
}

fn lookup_inbox(data_dir: &Path) -> Option<Arc<ValidatorLoopInbox>> {
    inbox_registry()
        .lock()
        .ok()
        .and_then(|registry| registry.get(&inbox_key(data_dir)).cloned())
}

// ---------------------------------------------------------------------------
// Transport messages.
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopEnvelope {
    schema: String,
    topology_id: String,
    frame: FramedMessage,
    auth: Option<TransportEnvelopeAuth>,
    /// The framed payload: the frame's payload hash is over these bytes.
    body_json: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopTxShareBody {
    entries: postfiat_types::MempoolState,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopTimeoutBody {
    votes: Vec<BlockTimeoutVoteFile>,
    /// The certificate that justifies the sender's current view, if any.
    certificate: Option<BlockTimeoutCertificateFile>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopAck {
    schema: String,
    from: String,
    to: String,
    message_id: String,
    admitted: u64,
    already_known: u64,
    refused: u64,
    detail: Vec<String>,
}

pub(crate) fn is_validator_loop_schema(schema: &str) -> bool {
    matches!(
        schema,
        VALIDATOR_LOOP_TX_SHARE_SCHEMA | VALIDATOR_LOOP_TIMEOUT_SCHEMA
    )
}

fn topic_for_schema(schema: &str) -> Option<&'static str> {
    match schema {
        VALIDATOR_LOOP_TX_SHARE_SCHEMA => Some(VALIDATOR_LOOP_TX_SHARE_TOPIC),
        VALIDATOR_LOOP_TIMEOUT_SCHEMA => Some(VALIDATOR_LOOP_TIMEOUT_TOPIC),
        _ => None,
    }
}

fn send_validator_loop_message(
    data_dir: &Path,
    topology: &NetworkTopology,
    local_node_id: &str,
    target: &str,
    schema: &str,
    body_json: &str,
    timeout_ms: u64,
) -> Result<ValidatorLoopAck, String> {
    let topic = topic_for_schema(schema)
        .ok_or_else(|| format!("validator loop schema `{schema}` has no topic"))?;
    let peer = topology
        .peer(target)
        .ok_or_else(|| format!("validator loop target `{target}` is not in topology"))?;
    let address = socket_address(&peer.host, peer.p2p_port);
    let frame = frame_message(
        &network_domain_from_topology(topology),
        local_node_id.to_string(),
        Some(target.to_string()),
        topic,
        body_json.as_bytes(),
    )
    .map_err(|error| format!("validator loop frame failed: {error}"))?;
    let auth = sign_transport_envelope_auth(data_dir, topology, local_node_id, &frame)?;
    let envelope = ValidatorLoopEnvelope {
        schema: schema.to_string(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth: Some(auth),
        body_json: body_json.to_string(),
    };
    let envelope_json = serde_json::to_string(&envelope)
        .map_err(|error| format!("validator loop envelope serialization failed: {error}"))?;
    let mut stream = connect_transport_stream(&address, timeout_ms, "validator loop dial")?;
    set_stream_timeout(&stream, timeout_ms)?;
    stream
        .write_all(envelope_json.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .and_then(|_| stream.flush())
        .map_err(|error| format!("validator loop send to `{target}` failed: {error}"))?;
    let line = read_transport_line(&stream, "validator loop ack read")?;
    let _ = stream.shutdown(std::net::Shutdown::Both);
    if let Ok(error) = serde_json::from_str::<serde_json::Value>(&line) {
        if error.get("schema").and_then(serde_json::Value::as_str)
            != Some(VALIDATOR_LOOP_ACK_SCHEMA)
        {
            return Err(format!(
                "validator loop peer `{target}` refused: {}",
                line.trim()
            ));
        }
    }
    let ack: ValidatorLoopAck = serde_json::from_str(&line)
        .map_err(|error| format!("validator loop ack parse failed: {error}"))?;
    if ack.from != target || ack.to != local_node_id {
        return Err(format!(
            "validator loop ack from `{}` is misaddressed",
            ack.from
        ));
    }
    Ok(ack)
}

/// Called by the transport service for the two validator-loop schemas. The
/// envelope must be signed by a validator in the topology and addressed here.
pub(crate) fn handle_validator_loop_line(
    stream: &mut TcpStream,
    data_dir: &Path,
    topology: &NetworkTopology,
    local_status: &StatusReport,
    line: &str,
) -> Result<(), String> {
    let envelope: ValidatorLoopEnvelope = serde_json::from_str(line)
        .map_err(|error| format!("validator loop envelope parse failed: {error}"))?;
    let topic = topic_for_schema(&envelope.schema).ok_or_else(|| {
        format!(
            "validator loop schema `{}` is not supported",
            envelope.schema
        )
    })?;
    if envelope.topology_id != topology.topology_id {
        return Err("validator loop envelope topology id mismatch".to_string());
    }
    if envelope.frame.topic != topic {
        return Err(format!(
            "validator loop envelope topic `{}` does not match its schema",
            envelope.frame.topic
        ));
    }
    if envelope.frame.to.as_deref() != Some(local_status.node_id.as_str()) {
        return Err("validator loop envelope is not addressed to this validator".to_string());
    }
    if envelope.frame.from == local_status.node_id || topology.peer(&envelope.frame.from).is_none()
    {
        return Err(format!(
            "validator loop sender `{}` is not a peer in topology",
            envelope.frame.from
        ));
    }
    if !verify_message_payload(
        &network_domain_from_topology(topology),
        &envelope.frame,
        envelope.body_json.as_bytes(),
    ) {
        return Err("validator loop envelope payload does not match its frame".to_string());
    }
    validate_transport_envelope_auth(envelope.auth.as_ref(), data_dir, topology, &envelope.frame)?;
    let mut ack = ValidatorLoopAck {
        schema: VALIDATOR_LOOP_ACK_SCHEMA.to_string(),
        from: local_status.node_id.clone(),
        to: envelope.frame.from.clone(),
        message_id: envelope.frame.message_id.clone(),
        ..ValidatorLoopAck::default()
    };
    match envelope.schema.as_str() {
        VALIDATOR_LOOP_TX_SHARE_SCHEMA => {
            let body: ValidatorLoopTxShareBody = serde_json::from_str(&envelope.body_json)
                .map_err(|error| format!("validator loop tx share parse failed: {error}"))?;
            if body.entries.len() > MAX_SHARE_ENTRIES_PER_MESSAGE {
                return Err(format!(
                    "validator loop tx share carries {} entries, above {MAX_SHARE_ENTRIES_PER_MESSAGE}",
                    body.entries.len()
                ));
            }
            let inbox = lookup_inbox(data_dir).ok_or_else(|| {
                "validator loop is not running on this validator; transactions not held".to_string()
            })?;
            let entries = body.entries.len() as u64;
            let mut queue = inbox
                .shared_entries
                .lock()
                .map_err(|_| "validator loop inbox poisoned".to_string())?;
            if queue.len() < SHARED_ENTRY_QUEUE_DEPTH {
                queue.push_back(body.entries);
                ack.admitted = entries;
                inbox.shared_entries_ready.notify_one();
            } else {
                // The sender keeps its copy and pushes it again on a timeout.
                ack.refused = entries;
                ack.detail
                    .push("shared transaction queue is full".to_string());
            }
        }
        VALIDATOR_LOOP_TIMEOUT_SCHEMA => {
            let body: ValidatorLoopTimeoutBody = serde_json::from_str(&envelope.body_json)
                .map_err(|error| format!("validator loop timeout parse failed: {error}"))?;
            let inbox = lookup_inbox(data_dir).ok_or_else(|| {
                "validator loop is not running on this validator; timeout vote not held".to_string()
            })?;
            if body.votes.len() > topology.peers.len() {
                return Err("validator loop timeout message carries too many votes".to_string());
            }
            {
                let mut votes = inbox
                    .timeout_votes
                    .lock()
                    .map_err(|_| "validator loop inbox poisoned".to_string())?;
                // Bounded: the loop drains this every poll.
                if votes.len() < MAX_TIMEOUT_VIEWS_HELD * topology.peers.len() {
                    ack.admitted = body.votes.len() as u64;
                    votes.extend(body.votes);
                } else {
                    ack.refused = body.votes.len() as u64;
                }
            }
            if let Some(certificate) = body.certificate {
                let mut certificates = inbox
                    .certificates
                    .lock()
                    .map_err(|_| "validator loop inbox poisoned".to_string())?;
                if certificates.len() < MAX_HELD_CERTIFICATES {
                    certificates.push(certificate);
                }
            }
        }
        other => return Err(format!("validator loop schema `{other}` is not supported")),
    }
    let ack_json = serde_json::to_string(&ack)
        .map_err(|error| format!("validator loop ack serialization failed: {error}"))?;
    stream
        .write_all(ack_json.as_bytes())
        .and_then(|_| stream.write_all(b"\n"))
        .and_then(|_| stream.flush())
        .map_err(|error| format!("validator loop ack write failed: {error}"))
}

// ---------------------------------------------------------------------------
// Mempool helpers.
// ---------------------------------------------------------------------------

fn mempool_tx_ids(mempool: &postfiat_types::MempoolState) -> Vec<String> {
    let mut ids = Vec::with_capacity(mempool.len());
    ids.extend(mempool.pending.iter().map(|entry| entry.tx_id.clone()));
    ids.extend(
        mempool
            .pending_payment_v2
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_asset_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_atomic_swaps
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_fastlane_primary
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_escrow_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_nft_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids.extend(
        mempool
            .pending_offer_transactions
            .iter()
            .map(|entry| entry.tx_id.clone()),
    );
    ids
}

/// The entries of `mempool` whose tx id `keep` accepts, in mempool order.
fn filter_mempool(
    mempool: &postfiat_types::MempoolState,
    mut keep: impl FnMut(&str) -> bool,
) -> postfiat_types::MempoolState {
    let mut out = postfiat_types::MempoolState::empty();
    out.pending = mempool
        .pending
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_payment_v2 = mempool
        .pending_payment_v2
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_asset_transactions = mempool
        .pending_asset_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_atomic_swaps = mempool
        .pending_atomic_swaps
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_fastlane_primary = mempool
        .pending_fastlane_primary
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_escrow_transactions = mempool
        .pending_escrow_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_nft_transactions = mempool
        .pending_nft_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out.pending_offer_transactions = mempool
        .pending_offer_transactions
        .iter()
        .filter(|entry| keep(&entry.tx_id))
        .cloned()
        .collect();
    out
}

/// Splits `mempool` into messages of at most `MAX_SHARE_ENTRIES_PER_MESSAGE`
/// entries, keeping mempool order (a sender's later sequence never goes
/// before its earlier one).
fn chunk_mempool(mempool: &postfiat_types::MempoolState) -> Vec<postfiat_types::MempoolState> {
    let ids = mempool_tx_ids(mempool);
    ids.chunks(MAX_SHARE_ENTRIES_PER_MESSAGE)
        .map(|chunk| {
            let chunk = chunk.iter().cloned().collect::<BTreeSet<_>>();
            filter_mempool(mempool, |tx_id| chunk.contains(tx_id))
        })
        .collect()
}

/// Removes mempool entries that already have a receipt on chain. Admission
/// dry-runs every pending entry first, so one committed entry left behind
/// would refuse every new transaction.
fn prune_committed_mempool_entries(data_dir: &Path) -> io::Result<usize> {
    let store = NodeStore::new(data_dir);
    let mempool = store.read_mempool()?;
    if mempool.is_empty() {
        return Ok(0);
    }
    let mut committed = BTreeSet::new();
    for tx_id in mempool_tx_ids(&mempool) {
        match store.read_receipts_for_tx_id(&tx_id)? {
            Some(receipts) => {
                if !receipts.is_empty() {
                    committed.insert(tx_id);
                }
            }
            // Legacy JSON storage has no receipt index: one full read.
            None => {
                committed = store
                    .read_receipts()?
                    .into_iter()
                    .map(|receipt| receipt.tx_id)
                    .filter(|tx_id| !tx_id.is_empty())
                    .collect();
                break;
            }
        }
    }
    if committed.is_empty() {
        return Ok(0);
    }
    store.retain_mempool_tx_ids(|tx_id| !committed.contains(tx_id))
}

/// Attempts and the pause between them when admission meets a committed
/// entry it cannot prune yet: a validator can see a block's ledger before its
/// receipts, and for that moment the entry looks stale but is not known final.
const STALE_ADMISSION_ATTEMPTS: usize = 20;
const STALE_ADMISSION_PAUSE_MS: u64 = 100;

/// Runs `admit`; on a "stale pending" refusal prunes committed entries and
/// tries again, for at most `STALE_ADMISSION_ATTEMPTS` attempts.
fn admit_with_stale_retry(data_dir: &Path, admit: impl Fn() -> io::Result<()>) -> io::Result<()> {
    let mut attempt = 1;
    loop {
        match admit() {
            Err(error)
                if error.to_string().contains("stale pending")
                    && attempt < STALE_ADMISSION_ATTEMPTS =>
            {
                attempt += 1;
                prune_committed_mempool_entries(data_dir)?;
                thread::sleep(Duration::from_millis(STALE_ADMISSION_PAUSE_MS));
            }
            other => return other,
        }
    }
}

fn admit_one<T: serde::Serialize>(
    data_dir: &Path,
    value: &T,
    admit: impl Fn(String) -> io::Result<()>,
) -> io::Result<()> {
    let json = serde_json::to_string(value)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    admit_with_stale_retry(data_dir, || admit(json.clone()))
}

/// Admits each entry in order. Refusals are counted, not fatal: the sender
/// keeps its copy and the transaction can still reach a proposer from there.
fn admit_shared_entries(
    data_dir: &Path,
    entries: &postfiat_types::MempoolState,
    ack: &mut ValidatorLoopAck,
) {
    let inbox = lookup_inbox(data_dir);
    let record = |tx_id: &str, result: io::Result<()>, ack: &mut ValidatorLoopAck| match result {
        Ok(()) => ack.admitted += 1,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => ack.already_known += 1,
        Err(error) => {
            ack.refused += 1;
            if ack.detail.len() < 4 {
                ack.detail.push(format!("{tx_id}: {error}"));
            }
        }
    };
    // Marked as received before admission: the loop must not push a
    // peer's transaction on to every peer again.
    if let Some(inbox) = inbox.as_ref() {
        if let Ok(mut received) = inbox.received_tx_ids.lock() {
            received.extend(mempool_tx_ids(entries));
        }
    }
    let data = data_dir.to_path_buf();
    for entry in &entries.pending {
        let result = admit_one(data_dir, &entry.transfer, |json| {
            postfiat_node::submit_signed_transfer_json_to_mempool(
                postfiat_node::SignedTransferJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_transfer_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_payment_v2 {
        let result = admit_one(data_dir, &entry.payment, |json| {
            postfiat_node::submit_signed_payment_v2_json_to_mempool(
                postfiat_node::SignedPaymentV2JsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_payment_v2_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_asset_transactions {
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_asset_transaction_json_to_mempool(
                postfiat_node::SignedAssetTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_asset_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_atomic_swaps {
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_atomic_swap_transaction_json_to_mempool(
                postfiat_node::SignedAtomicSwapTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_atomic_swap_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_fastlane_primary {
        let result =
            admit_fastlane_primary_to_mempool(data_dir, entry.transaction.clone()).map(|_| ());
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_escrow_transactions {
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_escrow_transaction_json_to_mempool(
                postfiat_node::SignedEscrowTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_escrow_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_nft_transactions {
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_nft_transaction_json_to_mempool(
                postfiat_node::SignedNftTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_nft_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
    for entry in &entries.pending_offer_transactions {
        let result = admit_one(data_dir, &entry.transaction, |json| {
            postfiat_node::submit_signed_offer_transaction_json_to_mempool(
                postfiat_node::SignedOfferTransactionJsonSubmitOptions {
                    data_dir: data.clone(),
                    signed_offer_transaction_json: json,
                },
            )
            .map(|_| ())
        });
        record(&entry.tx_id, result, ack);
    }
}

/// Admits transactions peers shared, in the order they arrived, until `stop`.
fn run_shared_entry_admission(data_dir: &Path, inbox: &ValidatorLoopInbox, stop: &AtomicBool) {
    loop {
        let next = {
            let Ok(mut queue) = inbox.shared_entries.lock() else {
                return;
            };
            loop {
                if stop.load(Ordering::Acquire) {
                    return;
                }
                if let Some(entries) = queue.pop_front() {
                    break entries;
                }
                queue = match inbox
                    .shared_entries_ready
                    .wait_timeout(queue, Duration::from_millis(200))
                {
                    Ok((queue, _)) => queue,
                    Err(_) => return,
                };
            }
        };
        let mut ack = ValidatorLoopAck::default();
        admit_shared_entries(data_dir, &next, &mut ack);
    }
}

/// Puts a failed proposal's transactions back into the local mempool.
fn readmit_batch(data_dir: &Path, batch_file: &Path) {
    let Ok(raw) = std::fs::read(batch_file) else {
        return;
    };
    let Ok(batch) = serde_json::from_slice::<postfiat_types::TransactionBatch>(&raw) else {
        return;
    };
    let mut entries = postfiat_types::MempoolState::empty();
    entries.pending = batch
        .transactions
        .into_iter()
        .map(|transfer| {
            postfiat_types::MempoolEntry::new(
                postfiat_execution::transfer_tx_id(&transfer),
                transfer,
            )
        })
        .collect();
    entries.pending_payment_v2 = batch
        .payments_v2
        .into_iter()
        .map(|payment| {
            postfiat_types::MempoolPaymentV2Entry::new(
                postfiat_execution::payment_v2_tx_id(&payment),
                payment,
            )
        })
        .collect();
    entries.pending_asset_transactions = batch
        .asset_transactions
        .into_iter()
        .map(|transaction| {
            postfiat_types::MempoolAssetTransactionEntry::new(
                postfiat_execution::asset_transaction_tx_id(&transaction),
                transaction,
            )
        })
        .collect();
    entries.pending_escrow_transactions = batch
        .escrow_transactions
        .into_iter()
        .map(|transaction| {
            postfiat_types::MempoolEscrowTransactionEntry::new(
                postfiat_execution::escrow_transaction_tx_id(&transaction),
                transaction,
            )
        })
        .collect();
    entries.pending_nft_transactions = batch
        .nft_transactions
        .into_iter()
        .map(|transaction| {
            postfiat_types::MempoolNftTransactionEntry::new(
                postfiat_execution::nft_transaction_tx_id(&transaction),
                transaction,
            )
        })
        .collect();
    entries.pending_offer_transactions = batch
        .offer_transactions
        .into_iter()
        .map(|transaction| {
            postfiat_types::MempoolOfferTransactionEntry::new(
                postfiat_execution::offer_transaction_tx_id(&transaction),
                transaction,
            )
        })
        .collect();
    let mut ack = ValidatorLoopAck::default();
    admit_shared_entries(data_dir, &entries, &mut ack);
}

// ---------------------------------------------------------------------------
// Peer workers: one FIFO per peer, so transactions reach each peer in the
// order this validator admitted them.
// ---------------------------------------------------------------------------

enum PeerJob {
    Share(postfiat_types::MempoolState),
    Timeout(String),
}

struct PeerWorkers {
    senders: BTreeMap<String, mpsc::SyncSender<PeerJob>>,
    handles: Vec<thread::JoinHandle<()>>,
}

impl PeerWorkers {
    fn start(
        data_dir: &Path,
        topology: &NetworkTopology,
        local_node_id: &str,
        peers: &[String],
        timeout_ms: u64,
        events: Arc<Mutex<Option<std::fs::File>>>,
    ) -> Self {
        let mut senders = BTreeMap::new();
        let mut handles = Vec::new();
        for peer in peers {
            let (sender, receiver) = mpsc::sync_channel::<PeerJob>(SHARE_QUEUE_DEPTH);
            let data_dir = data_dir.to_path_buf();
            let topology = topology.clone();
            let local = local_node_id.to_string();
            let target = peer.clone();
            let events = Arc::clone(&events);
            handles.push(thread::spawn(move || {
                while let Ok(job) = receiver.recv() {
                    let (schema, body, label) = match job {
                        PeerJob::Share(entries) => {
                            let count = entries.len();
                            match serde_json::to_string(&ValidatorLoopTxShareBody { entries }) {
                                Ok(body) => (
                                    VALIDATOR_LOOP_TX_SHARE_SCHEMA,
                                    body,
                                    format!("tx_share entries={count}"),
                                ),
                                Err(_) => continue,
                            }
                        }
                        PeerJob::Timeout(body) => {
                            (VALIDATOR_LOOP_TIMEOUT_SCHEMA, body, "timeout".to_string())
                        }
                    };
                    let result = send_validator_loop_message(
                        &data_dir, &topology, &local, &target, schema, &body, timeout_ms,
                    );
                    if let Err(error) = result {
                        write_loop_event(
                            &events,
                            &local,
                            "peer_send_failed",
                            serde_json::json!({ "to": target, "message": label, "error": error }),
                        );
                    }
                }
            }));
            senders.insert(peer.clone(), sender);
        }
        Self { senders, handles }
    }

    fn send(&self, peer: &str, job: PeerJob) {
        if let Some(sender) = self.senders.get(peer) {
            // A full queue drops the job: the peer is slow or down, and the
            // timeout path resends what matters.
            let _ = sender.try_send(job);
        }
    }

    fn share(&self, peer: &str, entries: &postfiat_types::MempoolState) {
        for chunk in chunk_mempool(entries) {
            self.send(peer, PeerJob::Share(chunk));
        }
    }

    fn share_all(&self, entries: &postfiat_types::MempoolState) {
        if entries.is_empty() {
            return;
        }
        for peer in self.senders.keys() {
            self.share(peer, entries);
        }
    }

    fn broadcast_timeout(&self, body: &ValidatorLoopTimeoutBody) {
        let Ok(json) = serde_json::to_string(body) else {
            return;
        };
        for peer in self.senders.keys() {
            self.send(peer, PeerJob::Timeout(json.clone()));
        }
    }

    fn stop(self) {
        drop(self.senders);
        for handle in self.handles {
            let _ = handle.join();
        }
    }
}

// ---------------------------------------------------------------------------
// Events and heartbeat file.
// ---------------------------------------------------------------------------

fn validator_loop_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(VALIDATOR_LOOP_DIR)
}

fn write_loop_event(
    events: &Arc<Mutex<Option<std::fs::File>>>,
    node_id: &str,
    event: &str,
    fields: serde_json::Value,
) {
    let mut record = serde_json::json!({
        "schema": "postfiat-validator-loop-event-v1",
        "unix_ms": unix_ms(),
        "node_id": node_id,
        "event": event,
    });
    if let (Some(record), serde_json::Value::Object(fields)) = (record.as_object_mut(), fields) {
        record.extend(fields);
    }
    let line = record.to_string();
    if let Ok(mut file) = events.lock() {
        if let Some(file) = file.as_mut() {
            let _ = writeln!(file, "{line}");
        }
    }
    if std::env::var_os("POSTFIAT_VALIDATOR_LOOP_QUIET").is_none() {
        eprintln!("validator-loop {line}");
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct ValidatorLoopHeartbeat {
    schema: String,
    node_id: String,
    pid: u32,
    unix_ms: u64,
    height: u64,
    view: u64,
}

fn write_heartbeat(data_dir: &Path, heartbeat: &ValidatorLoopHeartbeat) {
    let dir = validator_loop_dir(data_dir);
    let path = dir.join(VALIDATOR_LOOP_HEARTBEAT_FILE);
    let tmp = dir.join(format!("{VALIDATOR_LOOP_HEARTBEAT_FILE}.tmp"));
    if let Ok(json) = serde_json::to_vec(heartbeat) {
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }
}

fn clear_heartbeat(data_dir: &Path) {
    let _ = std::fs::remove_file(validator_loop_dir(data_dir).join(VALIDATOR_LOOP_HEARTBEAT_FILE));
}

/// True while a validator loop runs on this data directory (its heartbeat file
/// is fresh). rpc-serve then leaves block production to the loop.
pub(crate) fn validator_loop_is_live(data_dir: &Path) -> bool {
    let path = validator_loop_dir(data_dir).join(VALIDATOR_LOOP_HEARTBEAT_FILE);
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Ok(heartbeat) = serde_json::from_slice::<ValidatorLoopHeartbeat>(&bytes) else {
        return false;
    };
    unix_ms().saturating_sub(heartbeat.unix_ms) <= VALIDATOR_LOOP_STALE_AFTER_MS
}

// ---------------------------------------------------------------------------
// The loop.
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Clone, serde::Serialize)]
pub(crate) struct ValidatorLoopReport {
    pub(crate) node_id: String,
    pub(crate) blocks_proposed: u64,
    pub(crate) heartbeat_blocks_proposed: u64,
    pub(crate) proposals_failed: u64,
    pub(crate) timeout_votes_signed: u64,
    pub(crate) timeout_certificates_formed: u64,
    pub(crate) view_changes: u64,
    pub(crate) final_height: u64,
}

struct HeightContext {
    validator_ids: Vec<String>,
    quorum: usize,
    consensus_v2_active: bool,
}

struct LoopState {
    height: u64,
    view: u64,
    timeout_certificate: Option<(BlockTimeoutCertificateFile, PathBuf)>,
    view_entered: Instant,
    expected_since: Option<Instant>,
    last_block_at: Instant,
    proposed: BTreeSet<(u64, u64)>,
    timeout_sent_at: BTreeMap<(u64, u64), Instant>,
    leader_reshared: BTreeSet<(u64, u64)>,
    /// Rounds whose timer was restarted once because this validator had
    /// already prepare-voted on the proposal of that round.
    timer_extended: BTreeSet<(u64, u64)>,
    verified_votes: BTreeMap<(u64, u64), BTreeMap<String, BlockTimeoutVoteFile>>,
    failed_aggregations: BTreeSet<(u64, u64, usize)>,
    shared_tx_ids: BTreeSet<String>,
    context: Option<HeightContext>,
}

struct LoopRuntime<'a> {
    config: &'a ValidatorLoopConfig,
    node_id: String,
    loop_dir: PathBuf,
    events: Arc<Mutex<Option<std::fs::File>>>,
    workers: PeerWorkers,
    inbox: Arc<ValidatorLoopInbox>,
    report: ValidatorLoopReport,
}

impl LoopRuntime<'_> {
    fn event(&self, event: &str, fields: serde_json::Value) {
        write_loop_event(&self.events, &self.node_id, event, fields);
    }

    fn timeout_ms(&self, view: u64) -> u64 {
        validator_loop_view_timeout_ms(
            self.config.view_timeout_ms,
            self.config.max_view_timeout_ms,
            view,
        )
    }
}

fn read_tip_height(data_dir: &Path) -> Result<u64, String> {
    NodeStore::new(data_dir)
        .read_chain_tip()
        .map(|tip| tip.height)
        .map_err(|error| format!("validator loop chain tip read failed: {error}"))
}

fn height_context(data_dir: &Path, height: u64) -> Result<HeightContext, String> {
    let (_, validators) = live_consensus_v2_context(data_dir)
        .map_err(|error| format!("validator loop consensus context failed: {error}"))?;
    let genesis = NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|error| format!("validator loop genesis read failed: {error}"))?;
    Ok(HeightContext {
        validator_ids: validators.validator_ids(),
        quorum: validators.quorum,
        consensus_v2_active: consensus_v2_active_at(&genesis, height),
    })
}

/// Runs until `shutdown` is set. Returns what it did.
pub(crate) fn run_validator_loop(
    config: ValidatorLoopConfig,
    shutdown: &AtomicBool,
) -> Result<ValidatorLoopReport, String> {
    config.validate()?;
    let topology = read_topology_file(&config.topology_file)?;
    let local_status = status(NodeOptions {
        data_dir: config.data_dir.clone(),
    })
    .map_err(|error| format!("validator loop status failed: {error}"))?;
    validate_status_matches_topology(&local_status, &topology)?;
    let loop_dir = validator_loop_dir(&config.data_dir);
    std::fs::create_dir_all(loop_dir.join("rounds"))
        .map_err(|error| format!("validator loop directory create failed: {error}"))?;
    let events_file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(loop_dir.join(VALIDATOR_LOOP_EVENTS_FILE))
        .ok();
    let events = Arc::new(Mutex::new(events_file));
    let peers =
        active_transport_targets(&config.data_dir, &topology, &local_status, "validator loop")?;
    let inbox = register_inbox(&config.data_dir)?;
    let admission_stop = Arc::new(AtomicBool::new(false));
    let admission = {
        let inbox = Arc::clone(&inbox);
        let stop = Arc::clone(&admission_stop);
        let data_dir = config.data_dir.clone();
        thread::spawn(move || run_shared_entry_admission(&data_dir, &inbox, &stop))
    };
    let workers = PeerWorkers::start(
        &config.data_dir,
        &topology,
        &local_status.node_id,
        &peers,
        config.round_timeout_ms,
        Arc::clone(&events),
    );
    let mut runtime = LoopRuntime {
        config: &config,
        node_id: local_status.node_id.clone(),
        loop_dir,
        events,
        workers,
        inbox,
        report: ValidatorLoopReport {
            node_id: local_status.node_id.clone(),
            ..ValidatorLoopReport::default()
        },
    };
    runtime.event(
        "started",
        serde_json::json!({
            "height": local_status.block_height,
            "heartbeat_ms": config.heartbeat_interval_ms,
            "view_timeout_ms": config.view_timeout_ms,
            "max_view_timeout_ms": config.max_view_timeout_ms,
            "max_block_transactions": config.max_block_transactions,
        }),
    );
    let now = Instant::now();
    let mut state = LoopState {
        height: 0,
        view: 0,
        timeout_certificate: None,
        view_entered: now,
        expected_since: None,
        last_block_at: now,
        proposed: BTreeSet::new(),
        timeout_sent_at: BTreeMap::new(),
        leader_reshared: BTreeSet::new(),
        timer_extended: BTreeSet::new(),
        verified_votes: BTreeMap::new(),
        failed_aggregations: BTreeSet::new(),
        shared_tx_ids: BTreeSet::new(),
        context: None,
    };
    let mut last_heartbeat_write = now
        .checked_sub(Duration::from_millis(HEARTBEAT_FILE_REFRESH_MS))
        .unwrap_or(now);
    let poll = Duration::from_millis(config.poll_ms);
    let mut result = Ok(());
    while !shutdown.load(Ordering::Acquire) {
        if let Err(error) = loop_tick(&mut runtime, &mut state) {
            runtime.event("tick_error", serde_json::json!({ "error": error }));
        }
        if last_heartbeat_write.elapsed() >= Duration::from_millis(HEARTBEAT_FILE_REFRESH_MS) {
            last_heartbeat_write = Instant::now();
            write_heartbeat(
                &config.data_dir,
                &ValidatorLoopHeartbeat {
                    schema: "postfiat-validator-loop-heartbeat-v1".to_string(),
                    node_id: runtime.node_id.clone(),
                    pid: std::process::id(),
                    unix_ms: unix_ms(),
                    height: state.height,
                    view: state.view,
                },
            );
        }
        thread::sleep(poll);
    }
    clear_heartbeat(&config.data_dir);
    unregister_inbox(&config.data_dir);
    admission_stop.store(true, Ordering::Release);
    runtime.inbox.shared_entries_ready.notify_all();
    let _ = admission.join();
    runtime.report.final_height = match read_tip_height(&config.data_dir) {
        Ok(height) => height,
        Err(error) => {
            result = Err(error);
            0
        }
    };
    runtime.event(
        "stopped",
        serde_json::to_value(&runtime.report).unwrap_or_default(),
    );
    let LoopRuntime {
        workers, report, ..
    } = runtime;
    workers.stop();
    result.map(|()| report)
}

fn enter_height(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    height: u64,
) -> Result<(), String> {
    let previous = state.height;
    state.height = height;
    state.view = 0;
    state.timeout_certificate = None;
    state.view_entered = Instant::now();
    state.expected_since = None;
    if previous != 0 {
        state.last_block_at = Instant::now();
    }
    state.proposed.retain(|(h, _)| *h >= height);
    state.timeout_sent_at.retain(|(h, _), _| *h >= height);
    state.leader_reshared.retain(|(h, _)| *h >= height);
    state.timer_extended.retain(|(h, _)| *h >= height);
    state.verified_votes.retain(|(h, _), _| *h >= height);
    state.failed_aggregations.retain(|(h, _, _)| *h >= height);
    state.context = Some(height_context(&runtime.config.data_dir, height)?);
    let pruned = prune_committed_mempool_entries(&runtime.config.data_dir)
        .map_err(|error| format!("validator loop mempool prune failed: {error}"))?;
    runtime.event(
        "height",
        serde_json::json!({ "height": height, "pruned_committed_entries": pruned }),
    );
    Ok(())
}

fn loop_tick(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) -> Result<(), String> {
    let next_height = read_tip_height(&runtime.config.data_dir)?.saturating_add(1);
    if next_height != state.height || state.context.is_none() {
        enter_height(runtime, state, next_height)?;
    }

    // 1. Push transactions this validator admitted (RPC or local) to every peer.
    let mempool = NodeStore::new(&runtime.config.data_dir)
        .read_mempool()
        .map_err(|error| format!("validator loop mempool read failed: {error}"))?;
    let ids = mempool_tx_ids(&mempool);
    let received = runtime
        .inbox
        .received_tx_ids
        .lock()
        .map(|mut received| std::mem::take(&mut *received))
        .unwrap_or_default();
    state.shared_tx_ids.extend(received);
    let fresh = filter_mempool(&mempool, |tx_id| !state.shared_tx_ids.contains(tx_id));
    if !fresh.is_empty() {
        runtime.workers.share_all(&fresh);
        runtime.event(
            "tx_shared",
            serde_json::json!({ "height": state.height, "entries": fresh.len() }),
        );
    }
    let live_ids = ids.iter().cloned().collect::<BTreeSet<_>>();
    state.shared_tx_ids = live_ids;

    // 2. Timeout votes and certificates from peers.
    absorb_inbox(runtime, state)?;
    try_form_timeout_certificate(runtime, state, &mempool)?;

    // 3. Propose when it is this validator's turn and a block is expected.
    let context = state
        .context
        .as_ref()
        .ok_or_else(|| "validator loop height context missing".to_string())?;
    let pending = !mempool.is_empty();
    let heartbeat_due = state.last_block_at.elapsed()
        >= Duration::from_millis(runtime.config.heartbeat_interval_ms);
    let block_expected = state.view > 0 || pending || heartbeat_due;
    if !block_expected {
        state.expected_since = None;
        return Ok(());
    }
    let consensus_v2_active = context.consensus_v2_active;
    let leader =
        postfiat_ordering_fast::leader_for_view(&context.validator_ids, state.height, state.view)
            .map_err(|error| format!("validator loop leader selection failed: {error}"))?;
    let expected_since = *state.expected_since.get_or_insert_with(Instant::now);
    let round = (state.height, state.view);
    if leader == runtime.node_id && !state.proposed.contains(&round) {
        if propose(runtime, state, heartbeat_due)? {
            state.proposed.insert(round);
        }
        return Ok(());
    }

    // 4. View timer. Only consensus v2 has views to move to.
    if !consensus_v2_active {
        return Ok(());
    }
    let timeout = Duration::from_millis(runtime.timeout_ms(state.view));
    let waited = expected_since.elapsed();
    if waited >= timeout
        && !state.timeout_sent_at.contains_key(&round)
        && !state.timer_extended.contains(&round)
        && prepared_in_round(&runtime.config.data_dir, round)
    {
        // This validator already voted for this view's proposal, so its
        // proposer is alive and the round is under way. Give it one more
        // full timeout before voting to leave the view: a view change while
        // its commit is still being delivered would re-commit the same block
        // at the next view under a different header.
        state.timer_extended.insert(round);
        state.expected_since = Some(Instant::now());
        runtime.event(
            "timer_extended",
            serde_json::json!({
                "height": state.height,
                "view": state.view,
                "waited_ms": waited.as_millis() as u64,
            }),
        );
        return Ok(());
    }
    if waited >= timeout {
        let resend_due = state
            .timeout_sent_at
            .get(&round)
            .is_none_or(|sent| sent.elapsed() >= timeout);
        if resend_due {
            send_timeout_vote(runtime, state)?;
            runtime.workers.share_all(&mempool);
        }
    } else if pending
        && leader != runtime.node_id
        && waited >= timeout / 2
        && state.leader_reshared.insert(round)
    {
        // The proposer may have refused a transaction it saw out of order.
        runtime.workers.share(&leader, &mempool);
    }
    Ok(())
}

/// Whether this validator's durable safety record shows a prepare vote at
/// exactly `round` (the proposal of that view reached it).
fn prepared_in_round(data_dir: &Path, (height, view): (u64, u64)) -> bool {
    let Ok((domain, _)) = live_consensus_v2_context(data_dir) else {
        return false;
    };
    postfiat_node::read_consensus_v2_safety_state(data_dir, &domain, height)
        .ok()
        .and_then(|state| state.highest_prepare_round)
        .is_some_and(|prepared| prepared.height == height && prepared.view == view)
}

fn absorb_inbox(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) -> Result<(), String> {
    let certificates = runtime
        .inbox
        .certificates
        .lock()
        .map(|mut held| std::mem::take(&mut *held))
        .unwrap_or_default();
    for certificate in certificates {
        if certificate.block_height != state.height || certificate.view < state.view {
            continue;
        }
        let dir = runtime
            .loop_dir
            .join("timeouts")
            .join(format!("h{}", certificate.block_height))
            .join(format!("v{}", certificate.view));
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("validator loop timeout directory failed: {error}"))?;
        let path = dir.join("received-certificate.json");
        let json = serde_json::to_vec_pretty(&certificate)
            .map_err(|error| format!("validator loop certificate serialization failed: {error}"))?;
        std::fs::write(&path, json)
            .map_err(|error| format!("validator loop certificate write failed: {error}"))?;
        match verify_block_timeout_certificate_file(BlockTimeoutCertificateVerifyOptions {
            data_dir: runtime.config.data_dir.clone(),
            verify_block_log: false,
            certificate_file: path.clone(),
        }) {
            Ok(verified) => adopt_certificate(runtime, state, verified, path, "received"),
            Err(error) => runtime.event(
                "certificate_refused",
                serde_json::json!({
                    "height": certificate.block_height,
                    "view": certificate.view,
                    "error": error.to_string(),
                }),
            ),
        }
    }
    let votes = runtime
        .inbox
        .timeout_votes
        .lock()
        .map(|mut held| std::mem::take(&mut *held))
        .unwrap_or_default();
    for vote in votes {
        if vote.block_height != state.height || vote.view < state.view {
            continue;
        }
        let key = (vote.block_height, vote.view);
        if state
            .verified_votes
            .get(&key)
            .is_some_and(|votes| votes.contains_key(&vote.vote.validator))
        {
            continue;
        }
        if state.verified_votes.len() >= MAX_TIMEOUT_VIEWS_HELD
            && !state.verified_votes.contains_key(&key)
        {
            continue;
        }
        match postfiat_node::verify_block_timeout_vote_file(&runtime.config.data_dir, &vote) {
            Ok(()) => {
                state
                    .verified_votes
                    .entry(key)
                    .or_default()
                    .insert(vote.vote.validator.clone(), vote);
            }
            Err(error) => runtime.event(
                "timeout_vote_refused",
                serde_json::json!({
                    "height": vote.block_height,
                    "view": vote.view,
                    "from": vote.vote.validator,
                    "error": error.to_string(),
                }),
            ),
        }
    }
    Ok(())
}

fn try_form_timeout_certificate(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    mempool: &postfiat_types::MempoolState,
) -> Result<(), String> {
    let Some(quorum) = state.context.as_ref().map(|context| context.quorum) else {
        return Ok(());
    };
    // Highest view first: one certificate is enough to move past all below.
    let candidates = state
        .verified_votes
        .iter()
        .filter(|((height, view), votes)| {
            *height == state.height && *view >= state.view && votes.len() >= quorum
        })
        .map(|(key, votes)| (*key, votes.values().cloned().collect::<Vec<_>>()))
        .rev()
        .collect::<Vec<_>>();
    for ((height, view), votes) in candidates {
        if state
            .failed_aggregations
            .contains(&(height, view, votes.len()))
        {
            continue;
        }
        let dir = runtime
            .loop_dir
            .join("timeouts")
            .join(format!("h{height}"))
            .join(format!("v{view}"));
        std::fs::create_dir_all(&dir)
            .map_err(|error| format!("validator loop timeout directory failed: {error}"))?;
        let mut vote_files = Vec::with_capacity(votes.len());
        for vote in &votes {
            let path = dir.join(format!(
                "vote-{}.json",
                transport_artifact_component(&vote.vote.validator)
            ));
            let json = serde_json::to_vec_pretty(vote)
                .map_err(|error| format!("validator loop vote serialization failed: {error}"))?;
            std::fs::write(&path, json)
                .map_err(|error| format!("validator loop vote write failed: {error}"))?;
            vote_files.push(path);
        }
        let certificate_file = dir.join("certificate.json");
        match aggregate_block_timeout_certificate(BlockTimeoutCertificateOptions {
            data_dir: runtime.config.data_dir.clone(),
            verify_block_log: false,
            block_height: height,
            view,
            vote_files,
            certificate_file: certificate_file.clone(),
        }) {
            Ok(certificate) => {
                runtime.report.timeout_certificates_formed += 1;
                adopt_certificate(runtime, state, certificate, certificate_file, "formed");
                // The new proposer may have refused something out of order.
                if let Some(context) = state.context.as_ref() {
                    if let Ok(leader) = postfiat_ordering_fast::leader_for_view(
                        &context.validator_ids,
                        state.height,
                        state.view,
                    ) {
                        if leader != runtime.node_id {
                            runtime.workers.share(&leader, mempool);
                        }
                    }
                }
                return Ok(());
            }
            Err(error) => {
                state
                    .failed_aggregations
                    .insert((height, view, votes.len()));
                runtime.event(
                    "certificate_aggregation_failed",
                    serde_json::json!({
                        "height": height,
                        "view": view,
                        "votes": votes.len(),
                        "error": error.to_string(),
                    }),
                );
            }
        }
    }
    Ok(())
}

fn adopt_certificate(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    certificate: BlockTimeoutCertificateFile,
    path: PathBuf,
    how: &str,
) {
    if certificate.block_height != state.height || certificate.view < state.view {
        return;
    }
    let next_view = certificate.view.saturating_add(1);
    let high_qc = certificate
        .consensus_v2_certificate
        .as_ref()
        .and_then(|tc| tc.high_qc.as_ref())
        .map(|qc| qc.block.block_id.clone());
    runtime.report.view_changes += 1;
    runtime.event(
        "view_change",
        serde_json::json!({
            "height": state.height,
            "from_view": state.view,
            "to_view": next_view,
            "certificate": how,
            "certificate_votes": certificate.certificate.votes.len(),
            "high_qc_block": high_qc,
        }),
    );
    // Tell every peer, so a validator that missed some votes moves too.
    runtime
        .workers
        .broadcast_timeout(&ValidatorLoopTimeoutBody {
            votes: Vec::new(),
            certificate: Some(certificate.clone()),
        });
    state.view = next_view;
    state.timeout_certificate = Some((certificate, path));
    state.view_entered = Instant::now();
    state.expected_since = Some(state.view_entered);
}

fn send_timeout_vote(runtime: &mut LoopRuntime<'_>, state: &mut LoopState) -> Result<(), String> {
    let round = (state.height, state.view);
    let dir = runtime
        .loop_dir
        .join("timeouts")
        .join(format!("h{}", state.height))
        .join(format!("v{}", state.view));
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("validator loop timeout directory failed: {error}"))?;
    let first = !state.timeout_sent_at.contains_key(&round);
    state.timeout_sent_at.insert(round, Instant::now());
    // Durable and idempotent per (height, view): asking again returns the
    // vote already signed.
    let vote = match create_block_timeout_vote(BlockTimeoutVoteOptions {
        data_dir: runtime.config.data_dir.clone(),
        verify_block_log: false,
        key_file: runtime.config.key_file.clone(),
        validator_id: Some(runtime.node_id.clone()),
        block_height: state.height,
        view: state.view,
        high_qc_id: RPC_FINALITY_TIMEOUT_HIGH_QC_COMPAT.to_string(),
        vote_file: dir.join(format!(
            "own-{}.json",
            transport_artifact_component(&runtime.node_id)
        )),
    }) {
        Ok(vote) => vote,
        Err(error) => {
            runtime.event(
                "timeout_vote_failed",
                serde_json::json!({
                    "height": state.height,
                    "view": state.view,
                    "error": error.to_string(),
                }),
            );
            return Ok(());
        }
    };
    if first {
        runtime.report.timeout_votes_signed += 1;
    }
    runtime.event(
        if first {
            "timeout_vote"
        } else {
            "timeout_vote_resent"
        },
        serde_json::json!({
            "height": state.height,
            "view": state.view,
            "waited_ms": state.expected_since.map(|since| since.elapsed().as_millis() as u64),
            "view_timeout_ms": runtime.timeout_ms(state.view),
        }),
    );
    state
        .verified_votes
        .entry(round)
        .or_default()
        .insert(runtime.node_id.clone(), vote.clone());
    runtime
        .workers
        .broadcast_timeout(&ValidatorLoopTimeoutBody {
            votes: vec![vote],
            certificate: state
                .timeout_certificate
                .as_ref()
                .map(|(certificate, _)| certificate.clone()),
        });
    Ok(())
}

/// The batch whose block a timeout certificate's prepare QC fixes for this
/// height: from this validator's own earlier proposal, or from a vote request
/// it answered (the transport service keeps those batches).
fn find_reproposal_batch(
    runtime: &LoopRuntime<'_>,
    height: u64,
    payload_hash: &str,
) -> Option<(PathBuf, String)> {
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(runtime.loop_dir.join("rounds")) {
        for entry in entries.flatten() {
            let dir = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(&format!("h{height}-")) {
                candidates.push((
                    dir.join("round").join("block-proposal.json"),
                    dir.join("batch.json"),
                ));
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir(runtime.config.vote_dir.join("requests")) {
        let mut proposals = entries
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .ends_with(".proposal.json")
            })
            .filter_map(|entry| {
                let modified = entry.metadata().and_then(|meta| meta.modified()).ok()?;
                Some((modified, entry.path()))
            })
            .collect::<Vec<_>>();
        proposals.sort_by_key(|proposal| std::cmp::Reverse(proposal.0));
        for (_, proposal) in proposals
            .into_iter()
            .take(MAX_REPROPOSAL_REQUEST_FILES_SCANNED)
        {
            let name = proposal.file_name()?.to_string_lossy().to_string();
            let stem = name.strip_suffix(".proposal.json")?.to_string();
            candidates.push((
                proposal.clone(),
                proposal.with_file_name(format!("{stem}.batch.json")),
            ));
        }
    }
    candidates
        .into_iter()
        .find_map(|(proposal_file, batch_file)| {
            let proposal: BlockProposalFile =
                serde_json::from_slice(&std::fs::read(&proposal_file).ok()?).ok()?;
            (proposal.block_height == height
                && proposal.payload_hash == payload_hash
                && batch_file.is_file())
            .then_some((batch_file, proposal.batch_kind))
        })
}

/// Writes the empty heartbeat batch for `height`. Returns false when the
/// chain has not activated heartbeat blocks at that height: an empty batch
/// without one would repeat a batch id and be refused.
fn write_heartbeat_batch(data_dir: &Path, height: u64, batch_file: &Path) -> Result<bool, String> {
    let genesis = NodeStore::new(data_dir)
        .read_genesis()
        .map_err(|error| format!("validator loop genesis read failed: {error}"))?;
    let active = genesis
        .heartbeat_block_activation_height
        .is_some_and(|activation| height >= activation)
        && consensus_v2_active_at(&genesis, height);
    if !active {
        return Ok(false);
    }
    let domain = postfiat_mempool_dag::MempoolBatchDomain {
        chain_id: genesis.chain_id.clone(),
        genesis_hash: postfiat_execution::genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
    };
    let batch = postfiat_mempool_dag::build_heartbeat_batch(&domain, height)
        .map_err(|error| format!("validator loop heartbeat batch failed: {error}"))?
        .batch;
    let json = serde_json::to_vec_pretty(&batch)
        .map_err(|error| format!("validator loop heartbeat batch serialization failed: {error}"))?;
    std::fs::write(batch_file, json)
        .map_err(|error| format!("validator loop heartbeat batch write failed: {error}"))?;
    Ok(true)
}

/// Runs one certified round as proposer for (state.height, state.view).
/// Returns whether a proposal was attempted (the view is then spent).
fn propose(
    runtime: &mut LoopRuntime<'_>,
    state: &mut LoopState,
    heartbeat_due: bool,
) -> Result<bool, String> {
    let height = state.height;
    let view = state.view;
    let round_dir = runtime
        .loop_dir
        .join("rounds")
        .join(format!("h{height}-v{view}-{}", unix_ms()));
    std::fs::create_dir_all(&round_dir)
        .map_err(|error| format!("validator loop round directory failed: {error}"))?;
    let batch_file = round_dir.join("batch.json");
    let required_payload = state
        .timeout_certificate
        .as_ref()
        .and_then(|(certificate, _)| certificate.consensus_v2_certificate.as_ref())
        .and_then(|certificate| certificate.high_qc.as_ref())
        .map(|qc| qc.block.payload_hash.clone());
    let (batch_kind, transaction_count, kind, reproposal) = if let Some(payload_hash) =
        required_payload
    {
        // The certificate's prepare QC fixes the block of this view.
        match find_reproposal_batch(runtime, height, &payload_hash) {
            Some((source, batch_kind)) => {
                std::fs::copy(&source, &batch_file)
                    .map_err(|error| format!("validator loop re-proposal copy failed: {error}"))?;
                (batch_kind, None, "reproposal", true)
            }
            None => {
                runtime.event(
                    "reproposal_batch_missing",
                    serde_json::json!({ "height": height, "view": view, "payload_hash": payload_hash }),
                );
                return Ok(true);
            }
        }
    } else {
        match create_mempool_batch(MempoolBatchOptions {
            data_dir: runtime.config.data_dir.clone(),
            batch_file: batch_file.clone(),
            max_transactions: runtime.config.max_block_transactions,
        }) {
            Ok(batch) => (
                "transparent".to_string(),
                Some(batch.transaction_count()),
                "transactions",
                false,
            ),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if !(heartbeat_due || view > 0) {
                    // Everything pending was already final or invalid.
                    return Ok(false);
                }
                if !write_heartbeat_batch(&runtime.config.data_dir, height, &batch_file)? {
                    runtime.event(
                        "heartbeat_not_active",
                        serde_json::json!({ "height": height, "view": view }),
                    );
                    return Ok(true);
                }
                ("transparent".to_string(), Some(0), "heartbeat", false)
            }
            Err(error) => {
                runtime.event(
                    "batch_failed",
                    serde_json::json!({ "height": height, "view": view, "error": error.to_string() }),
                );
                return Ok(true);
            }
        }
    };
    let started = Instant::now();
    let result = transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
        data_dir: runtime.config.data_dir.clone(),
        topology_file: runtime.config.topology_file.clone(),
        batch_kind: Some(batch_kind),
        batch_file: batch_file.clone(),
        key_file: runtime.config.key_file.clone(),
        proposal_key_file: Some(runtime.config.key_file.clone()),
        require_local_proposer: true,
        require_signed_proposal: true,
        allow_peer_failures: false,
        quorum_early_full_propagation: runtime.config.quorum_early_full_propagation,
        artifact_dir: round_dir.join("round"),
        block_height: Some(height),
        view: Some(view),
        timeout_certificate_file: state
            .timeout_certificate
            .as_ref()
            .map(|(_, path)| path.clone()),
        timeout_ms: runtime.config.round_timeout_ms,
        send_retries: runtime.config.send_retries,
        retry_backoff_ms: runtime.config.retry_backoff_ms,
        vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
        local_apply_before_certified_send: true,
        defer_certified_sends: true,
        commit_processed_dir: None,
        required_parent: None,
    });
    let round_ms = started.elapsed().as_millis() as u64;
    let finalized = read_tip_height(&runtime.config.data_dir)? >= height;
    let timings = result.as_ref().ok().map(|report| {
        serde_json::json!({
            "outbox_resume_ms": report.timings.outbox_resume_ms,
            "proposal_ms": report.timings.proposal_ms,
            "vote_requests_ms": report.timings.vote_requests_ms,
            "certificate_ms": report.timings.certificate_ms,
            "consensus_v2_precommit_votes_ms": report.timings.consensus_v2_precommit_votes_ms,
            "local_apply_ms": report.timings.local_apply_ms,
            "certified_sends_ms": report.timings.certified_sends_ms,
        })
    });
    match result {
        Ok(_) if finalized => {
            runtime.report.blocks_proposed += 1;
            if transaction_count == Some(0) {
                runtime.report.heartbeat_blocks_proposed += 1;
            }
            runtime.event(
                "block",
                serde_json::json!({
                    "height": height,
                    "view": view,
                    "kind": kind,
                    "transactions": transaction_count,
                    "round_ms": round_ms,
                    "round_timings_ms": timings,
                }),
            );
        }
        other => {
            runtime.report.proposals_failed += 1;
            let error = match other {
                Ok(_) => "round returned without finalising the block locally".to_string(),
                Err(error) => error,
            };
            runtime.event(
                "proposal_failed",
                serde_json::json!({
                    "height": height,
                    "view": view,
                    "kind": kind,
                    "round_ms": round_ms,
                    "error": error,
                }),
            );
            if !finalized && !reproposal {
                readmit_batch(&runtime.config.data_dir, &batch_file);
            }
        }
    }
    Ok(true)
}

// ---------------------------------------------------------------------------
// RPC: finality submits become "admit, then wait for the loop".
// ---------------------------------------------------------------------------

/// Admits one parsed transaction into the mempool of a data directory.
type LoopAdmit = Box<dyn Fn(&Path) -> io::Result<()>>;

struct LoopSubmit {
    tx_id: String,
    schema: &'static str,
    event: &'static str,
    admit: LoopAdmit,
}

fn parse_loop_submit(request: &RpcRequest) -> Option<Result<LoopSubmit, (String, String)>> {
    fn param<'a>(request: &'a RpcRequest, key: &str) -> Result<&'a str, (String, String)> {
        request
            .params
            .get(key)
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| {
                (
                    "rpc_protocol_error".to_string(),
                    format!("missing or empty {key}"),
                )
            })
    }
    fn parsed<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, (String, String)> {
        serde_json::from_str(json).map_err(|error| {
            (
                "rpc_protocol_error".to_string(),
                format!("signed transaction JSON parse failed: {error}"),
            )
        })
    }
    let build = || -> Result<LoopSubmit, (String, String)> {
        match request.method.as_str() {
            "mempool_submit_signed_transfer_finality" => {
                let json = param(request, "signed_transfer_json")?.to_string();
                let signed: postfiat_types::SignedTransfer = parsed(&json)?;
                Ok(LoopSubmit {
                    tx_id: postfiat_execution::transfer_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-transfer-finality-v1",
                    event: "mempool_submit_signed_transfer_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_transfer_json_to_mempool(
                            postfiat_node::SignedTransferJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_transfer_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_payment_v2_finality" => {
                let json = param(request, "signed_payment_v2_json")?.to_string();
                let signed: postfiat_types::SignedPaymentV2 = parsed(&json)?;
                Ok(LoopSubmit {
                    tx_id: postfiat_execution::payment_v2_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-payment-v2-finality-v1",
                    event: "mempool_submit_signed_payment_v2_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_payment_v2_json_to_mempool(
                            postfiat_node::SignedPaymentV2JsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_payment_v2_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_asset_transaction_finality" => {
                let json = param(request, "signed_asset_transaction_json")?.to_string();
                let signed: postfiat_types::SignedAssetTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    tx_id: postfiat_execution::asset_transaction_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-asset-transaction-finality-v1",
                    event: "mempool_submit_signed_asset_transaction_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_asset_transaction_json_to_mempool(
                            postfiat_node::SignedAssetTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_asset_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            "mempool_submit_signed_escrow_transaction_finality" => {
                let json = param(request, "signed_escrow_transaction_json")?.to_string();
                let signed: postfiat_types::SignedEscrowTransaction = parsed(&json)?;
                Ok(LoopSubmit {
                    tx_id: postfiat_execution::escrow_transaction_tx_id(&signed),
                    schema: "postfiat-rpc-mempool-submit-signed-escrow-transaction-finality-v1",
                    event: "mempool_submit_signed_escrow_transaction_finality",
                    admit: Box::new(move |data_dir| {
                        postfiat_node::submit_signed_escrow_transaction_json_to_mempool(
                            postfiat_node::SignedEscrowTransactionJsonSubmitOptions {
                                data_dir: data_dir.to_path_buf(),
                                signed_escrow_transaction_json: json.clone(),
                            },
                        )
                        .map(|_| ())
                    }),
                })
            }
            _ => Err((String::new(), String::new())),
        }
    };
    match build() {
        Err((code, _)) if code.is_empty() => None,
        other => Some(other),
    }
}

fn confirmed_finality(data_dir: &Path, tx_id: &str) -> Option<TxFinalityReport> {
    tx_finality(TxFinalityQueryOptions {
        data_dir: data_dir.to_path_buf(),
        tx_id: tx_id.to_string(),
        audit_block_log: false,
    })
    .ok()
    .filter(|finality| finality.confirmed)
}

/// When a validator loop runs on this node, a finality submit admits the
/// transaction (the loop shares it and a proposer includes it) and waits
/// until it is final here. Returns `None` to keep the existing path: no loop
/// is running, or the method is not one the loop answers.
pub(crate) fn rpc_submit_via_validator_loop(
    request: &RpcRequest,
    context: &RpcServeConnectionContext,
) -> Option<RpcResponse> {
    if !validator_loop_is_live(&context.data_dir) {
        return None;
    }
    let submit = match parse_loop_submit(request)? {
        Ok(submit) => submit,
        Err((code, message)) => {
            return Some(rpc_serve_error_response(&request.id, &code, &message))
        }
    };
    let total_start = Instant::now();
    let result = (|| -> Result<RpcResponse, (String, String)> {
        let mut replay = true;
        let mut mempool_submit_ms = 0.0;
        if confirmed_finality(&context.data_dir, &submit.tx_id).is_none() {
            replay = false;
            let admit_start = Instant::now();
            let admitted = {
                let _guard = context.mempool_mutation_lock.lock().map_err(|_| {
                    (
                        "rpc_mempool_mutation_lock_poisoned".to_string(),
                        "mempool mutation lock poisoned".to_string(),
                    )
                })?;
                let _ = prune_committed_mempool_entries(&context.data_dir);
                admit_with_stale_retry(&context.data_dir, || (submit.admit)(&context.data_dir))
            };
            mempool_submit_ms = monotonic_elapsed_ms(admit_start);
            match admitted {
                Ok(()) => {}
                // Already pending here (a retry, or a peer pushed it first).
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    if confirmed_finality(&context.data_dir, &submit.tx_id).is_none() {
                        return Err((
                            "rpc_finality_submit_failed".to_string(),
                            format!("{} admission failed: {error}", submit.event),
                        ));
                    }
                }
            }
        }
        let wait_start = Instant::now();
        let wait_ms = validator_loop_rpc_finality_wait_ms();
        let deadline = Duration::from_millis(wait_ms);
        let finality = loop {
            if let Some(finality) = confirmed_finality(&context.data_dir, &submit.tx_id) {
                break finality;
            }
            if wait_start.elapsed() >= deadline {
                return Err((
                    "rpc_finality_timeout".to_string(),
                    format!(
                        "transaction `{}` was admitted but is not final after {} ms; it stays pending",
                        submit.tx_id, wait_ms
                    ),
                ));
            }
            thread::sleep(Duration::from_millis(VALIDATOR_LOOP_RPC_FINALITY_POLL_MS));
        };
        if !finality.receipt.accepted {
            return Err((
                "rpc_finality_submit_failed".to_string(),
                format!(
                    "transaction `{}` was final with rejected receipt `{}`: {}",
                    submit.tx_id, finality.receipt.code, finality.receipt.message
                ),
            ));
        }
        let result = RpcMempoolSubmitSignedTransferFinalityReport {
            schema: submit.schema.to_string(),
            tx_id: submit.tx_id.clone(),
            finality,
            round_report_file: String::new(),
            artifact_dir: validator_loop_dir(&context.data_dir).display().to_string(),
            readiness_wait_ms: 0.0,
            mempool_submit_ms,
            mempool_batch_ms: 0.0,
            certified_round_ms: monotonic_elapsed_ms(wait_start),
            total_ms: monotonic_elapsed_ms(total_start),
            certified_sends_deferred: true,
            round_ok: true,
            idempotent_replay: replay,
            step_timings: RpcFinalityStepTimings::default(),
        };
        success_response(
            &request.id,
            &result,
            vec![RpcEvent::new(
                submit.event,
                submit.tx_id.clone(),
                "transaction finalized by the validator block loop",
            )],
        )
        .map_err(|error| {
            (
                "rpc_finality_submit_failed".to_string(),
                format!("finality RPC response serialization failed: {error}"),
            )
        })
    })();
    Some(match result {
        Ok(response) => response,
        Err((code, message)) => rpc_serve_error_response(&request.id, &code, &message),
    })
}

// ---------------------------------------------------------------------------
// `transport-validator-node`: transport service plus block loop.
// ---------------------------------------------------------------------------

fn parse_u64_flag(flags: &[String], flag: &str, default: u64) -> Result<u64, String> {
    flag_value(flags, flag)
        .map(|value| {
            value
                .parse::<u64>()
                .map_err(|_| format!("{flag} must be a u64"))
        })
        .unwrap_or(Ok(default))
}

pub(crate) fn run_transport_validator_node_cli(flags: &[String]) -> Result<(), String> {
    let signer_socket = flag_value(flags, "--finality-signer-socket").map(PathBuf::from);
    if signer_socket.is_some()
        && (flag_present(flags, "--key-file") || flag_present(flags, "--unsafe-devnet-file-signer"))
    {
        return Err("validator_signer_flags_conflict: --finality-signer-socket replaces --key-file and --unsafe-devnet-file-signer".to_string());
    }
    if signer_socket.is_some() {
        postfiat_node::enter_validator_signer_socket_mode();
    } else {
        require_unsafe_devnet_file_signer(flags, "transport validator node")?;
    }
    require_transactional_or_unsafe_devnet_json_storage(flags, "transport validator node")?;
    let data_dir = PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
    let topology_file = PathBuf::from(flag_value(flags, "--topology").ok_or("missing --topology")?);
    let key_file = match &signer_socket {
        Some(socket) => socket.clone(),
        None => PathBuf::from(flag_value(flags, "--key-file").ok_or("missing --key-file")?),
    };
    let vote_dir = PathBuf::from(flag_value(flags, "--vote-dir").ok_or("missing --vote-dir")?);
    let connections_per_pass = flag_value(flags, "--max-connections")
        .map(|value| {
            value
                .parse::<usize>()
                .map_err(|_| "--max-connections must be a usize".to_string())
        })
        .unwrap_or(Ok(DEFAULT_NODE_SERVE_CONNECTIONS_PER_PASS))?;
    let timeout_ms = parse_u64_flag(flags, "--timeout-ms", 30_000)?;
    let bind_host = flag_value(flags, "--bind-host").map(str::to_string);
    let event_log = flag_value(flags, "--event-log").map(PathBuf::from);
    let require_signed_proposal = !flag_present(flags, "--allow-unsigned-proposal");
    let config = ValidatorLoopConfig {
        data_dir: data_dir.clone(),
        topology_file: topology_file.clone(),
        key_file: key_file.clone(),
        vote_dir: vote_dir.clone(),
        heartbeat_interval_ms: parse_u64_flag(
            flags,
            "--heartbeat-ms",
            DEFAULT_HEARTBEAT_INTERVAL_MS,
        )?,
        view_timeout_ms: parse_u64_flag(flags, "--view-timeout-ms", DEFAULT_VIEW_TIMEOUT_MS)?,
        max_view_timeout_ms: parse_u64_flag(
            flags,
            "--max-view-timeout-ms",
            DEFAULT_MAX_VIEW_TIMEOUT_MS,
        )?,
        poll_ms: parse_u64_flag(flags, "--poll-ms", DEFAULT_LOOP_POLL_MS)?,
        max_block_transactions: parse_u64_flag(
            flags,
            "--max-block-transactions",
            postfiat_mempool_dag::MAX_BATCH_TRANSACTIONS as u64,
        )? as usize,
        round_timeout_ms: parse_u64_flag(
            flags,
            "--round-timeout-ms",
            DEFAULT_LOOP_ROUND_TIMEOUT_MS,
        )?,
        send_retries: parse_u64_flag(flags, "--send-retries", 2)? as usize,
        retry_backoff_ms: parse_u64_flag(flags, "--retry-backoff-ms", 50)?,
        quorum_early_full_propagation: !flag_present(flags, "--no-quorum-early-full-propagation"),
    };
    config.validate()?;
    let shutdown = transport_runtime::transport_validator_shutdown_flag();
    let loop_handle = thread::spawn(move || run_validator_loop(config, shutdown));
    let serve_result = loop {
        let result = transport_validator_serve(
            data_dir.clone(),
            topology_file.clone(),
            key_file.clone(),
            vote_dir.clone(),
            bind_host.clone(),
            connections_per_pass,
            timeout_ms,
            event_log.clone(),
            require_signed_proposal,
            signer_socket.clone(),
        );
        if result.is_err() || shutdown.load(Ordering::Acquire) {
            break result.map(|_| ());
        }
    };
    shutdown.store(true, Ordering::Release);
    let loop_report = loop_handle
        .join()
        .map_err(|_| "validator loop thread panicked".to_string())?;
    serve_result?;
    let report = loop_report?;
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| format!("validator loop report serialization failed: {error}"))?;
    println!("{json}");
    Ok(())
}

#[cfg(test)]
#[path = "validator_loop_tests.rs"]
mod tests;
