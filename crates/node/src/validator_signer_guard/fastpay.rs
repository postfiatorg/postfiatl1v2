//! The signer's own FastPay and owned-lane record: what this key has already
//! signed for each owned input version and each FastPay lock, kept in an
//! append-only file beside the consensus guard state and written before the
//! signature is made.
//!
//! The signer enforces a stricter cross-committee rule than the node's own
//! lock table (`reserve_owned_input_locks` in `consensus_artifacts.rs`, which
//! scopes locks by `registry_id`): across committees, for one owned input
//! `(object id, version)` the key signs at most one order. Owned-lane v2
//! transfers and unwraps and FastPay v3 transfers and unwraps share one table,
//! so a transfer and an unwrap cannot both get a vote for the same input
//! version. An order is identified as the node identifies it: a v2 order by
//! its order hash, a v3 order by its lock id, which the signer recomputes
//! from the order.
//!
//! The node has no equivalent rule for apply acknowledgements and fence
//! statuses: it derives them from its certified ledger. The signer keeps them
//! consistent per lock, keyed on the decision and the order digest only (a
//! certificate digest is not unique per order: any quorum subset of votes
//! makes another, and a block may anchor another certificate than the one a
//! node applied first):
//!
//! - an apply acknowledgement and a confirmed fence status name the order
//!   this key voted for, when it voted;
//! - fence statuses give one terminal answer per lock: confirmed for one
//!   order digest, or cancelled;
//! - no "not terminal" fence status at or above a height where this key
//!   signed a terminal fence status for the lock;
//! - no new vote, and no acknowledgement, for a lock it signed cancelled.
//!
//! An acknowledgement is not a terminal answer: the node rolls a minority
//! effect back when a block anchors another certificate, and the lock may
//! then be cancelled through recovery.
//!
//! The signer cannot check these from the signed bytes alone, so the request
//! carries the typed message as JSON (`payload_json`). The signer re-encodes it
//! with the node's own encoder and refuses unless the bytes are identical.

use super::*;
use std::collections::HashMap;

const LEGACY_SCHEMA: &str = "postfiat.validator-signer.fastpay.v1";
const SCHEMA: &str = "postfiat.validator-signer.fastpay.v2";
/// One record for every lane the signer guards (FastPay, the owned lane,
/// FastSwap); keys are prefixed by lane.
pub(super) const FASTPAY_WAL: &str = "lanes.wal";
/// One FastPay request adds at most this many entries: an order adds one
/// per input (the protocol allows `MAX_OWNED_INPUTS_PER_TRANSFER`) and one
/// for its lock.
const MAX_FASTPAY_ENTRIES_PER_REQUEST: usize = postfiat_types::MAX_OWNED_INPUTS_PER_TRANSFER + 1;
/// One FastSwap request adds at most this many entries: a catch-up effects
/// vote consuming up to 40 unreserved objects adds at most 42 entries
/// (40 `fso` + 1 `fsw` + 1 `fst`).
pub(super) const MAX_ENTRIES_PER_REQUEST: usize = 128;
/// One record line holds at most this many entries.
const MAX_ENTRIES_PER_RECORD: usize = 2_100;
const MAX_RECORD_BYTES: usize = 1024 * 1024;

/// Record entries: `(key, value)`.
pub(super) type Entries = Vec<(String, String)>;

pub(crate) fn is_fastpay_context(context: &[u8]) -> bool {
    [
        postfiat_execution::OWNED_TRANSFER_CONTEXT,
        postfiat_execution::OWNED_UNWRAP_CONTEXT,
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
        postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
        postfiat_types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1,
    ]
    .contains(&context)
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    schema: String,
    entries: Vec<(String, String)>,
    digest: String,
}

fn record_digest(schema: &str, entries: &[(String, String)]) -> io::Result<String> {
    Ok(hash_hex(
        schema,
        &serde_json::to_vec(entries).map_err(malformed)?,
    ))
}

/// The append-only file and its entries in memory.
pub(super) struct FastPayLedger {
    file: File,
    entries: HashMap<String, String>,
}

impl FastPayLedger {
    /// Creates `<guard>/lanes.wal` at initialization and syncs the directory.
    pub(super) fn create(directory: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(directory.join(FASTPAY_WAL))?;
        sync_file(&file, false)?;
        sync_directory(directory)?;
        Self::read(file)
    }

    /// Opens `<guard>/lanes.wal`; a missing record refuses to open (it is
    /// created once, at initialization).
    pub(super) fn open(directory: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(directory.join(FASTPAY_WAL))
            .map_err(|error| {
                if error.kind() == io::ErrorKind::NotFound {
                    refusal(
                        "validator_signer_state_invalid",
                        format!("{FASTPAY_WAL} is missing; the signer will not start an empty lane record"),
                    )
                } else {
                    error
                }
            })?;
        Self::read(file)
    }

    /// The one-time step for a guard an older version created.
    pub(super) fn open_or_create(directory: &Path) -> io::Result<Self> {
        if directory.join(FASTPAY_WAL).exists() {
            Self::open(directory)
        } else {
            Self::create(directory)
        }
    }

    /// Reads the record under the guard's exclusive lock. A final line
    /// without its newline was never followed by a signature (the append is
    /// synced before signing) and is cut off; any other unreadable or
    /// tampered line refuses to open.
    fn read(mut file: File) -> io::Result<Self> {
        owned_private(&file.metadata()?, false)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let committed = match bytes.iter().rposition(|byte| *byte == b'\n') {
            Some(last) => last + 1,
            None => 0,
        };
        if committed < bytes.len() {
            file.set_len(committed as u64)?;
            sync_file(&file, false)?;
        }
        let mut entries = HashMap::new();
        for (index, line) in bytes[..committed].split(|byte| *byte == b'\n').enumerate() {
            if line.is_empty() {
                continue;
            }
            let record: Record = serde_json::from_slice(line).map_err(|error| {
                refusal(
                    "validator_signer_state_invalid",
                    format!("{FASTPAY_WAL} line {}: {error}", index + 1),
                )
            })?;
            if !matches!(record.schema.as_str(), SCHEMA | LEGACY_SCHEMA)
                || record.digest != record_digest(&record.schema, &record.entries)?
            {
                return Err(refusal(
                    "validator_signer_state_invalid",
                    format!("{FASTPAY_WAL} line {} fails its checksum", index + 1),
                ));
            }
            // A later record replaces an earlier value: FastSwap round and
            // lock marks advance. FastPay entries are written once.
            for (key, value) in record.entries {
                if (record.schema == SCHEMA && key.starts_with("in|"))
                    || (record.schema == LEGACY_SCHEMA && key.starts_with("input|"))
                {
                    return Err(refusal(
                        "validator_signer_state_invalid",
                        format!(
                            "{FASTPAY_WAL} line {} has key prefix incompatible with schema {}",
                            index + 1,
                            record.schema
                        ),
                    ));
                }
                let key = if record.schema == LEGACY_SCHEMA && key.starts_with("in|") {
                    legacy_input_key(&key)?
                } else {
                    key
                };
                if key.starts_with("input|")
                    && entries.get(&key).is_some_and(|prior| prior != &value)
                {
                    return Err(refusal(
                        "validator_signer_state_invalid",
                        "conflicting owned input votes in lane history",
                    ));
                }
                entries.insert(key, value);
            }
        }
        Ok(Self { file, entries })
    }

    pub(super) fn get(&self, key: &str) -> Option<&String> {
        self.entries.get(key)
    }

    /// Encodes one record, refusing (without writing) one that is too large.
    pub(super) fn encode(new: Entries) -> io::Result<(Vec<u8>, Entries)> {
        if new.len() > MAX_ENTRIES_PER_RECORD {
            return Err(malformed("too many FastPay entries in one request"));
        }
        // Older signers must refuse a journal whose input reservations they
        // cannot interpret. Other lane record types retain their old encoding.
        let schema = if new.iter().any(|(key, _)| key.starts_with("input|")) {
            SCHEMA
        } else {
            LEGACY_SCHEMA
        };
        let record = Record {
            schema: schema.to_string(),
            digest: record_digest(schema, &new)?,
            entries: new,
        };
        let mut line = serde_json::to_vec(&record).map_err(malformed)?;
        if line.len() > MAX_RECORD_BYTES {
            return Err(malformed("FastPay record too large"));
        }
        line.push(b'\n');
        Ok((line, record.entries))
    }

    /// Appends one encoded record and syncs it. Only then may the caller sign.
    pub(super) fn append(
        &mut self,
        guard_dir: &Path,
        line: &[u8],
        entries: Entries,
    ) -> io::Result<()> {
        if crate::crash_injection::split_append_lanes_and_kill(guard_dir, &mut self.file, line)? {
            return Ok(());
        }
        self.file.write_all(line)?;
        crate::crash_injection::maybe_inject_sync_error("C8l", guard_dir)?;
        sync_file(&self.file, true)?;
        for (key, value) in entries {
            self.entries.insert(key, value);
        }
        Ok(())
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }
}

/// What one FastPay request claims, decoded from the typed payload whose
/// encoding equals the signed bytes.
enum Claim {
    /// An owned-lane or FastPay order vote: these inputs, this order.
    Order {
        chain_id: String,
        genesis_hash: String,
        inputs: Vec<(String, u64)>,
        identity: String,
        /// v3 only: the lock id and the order digest.
        lock: Option<(String, String)>,
    },
    /// An apply acknowledgement: this validator applied a certificate of
    /// this order.
    Ack {
        chain_id: String,
        genesis_hash: String,
        validator_id: String,
        lock_id: String,
        order_digest: String,
    },
    /// A fence status: terminal (`Some`) or not terminal at the height.
    Fence {
        chain_id: String,
        genesis_hash: String,
        validator_id: String,
        lock_id: String,
        terminal: Option<Terminal>,
        observed_height: u64,
    },
    /// A recovery-v2 cancel attestation: claims these inputs are locked to at
    /// most `lock_id` across committees so the validator cannot also vote for a
    /// conflicting order.
    CancelAttestation {
        chain_id: String,
        genesis_hash: String,
        validator_id: String,
        lock_id: String,
        inputs: Vec<(String, u64)>,
    },
}

/// A terminal answer, keyed on the decision and order digest only.
#[derive(Clone, PartialEq, Eq)]
enum Terminal {
    Confirmed { order_digest: String },
    Cancelled,
}

impl Terminal {
    fn encode(&self) -> String {
        match self {
            Self::Confirmed { order_digest } => format!("confirmed|{order_digest}"),
            Self::Cancelled => "cancelled".to_string(),
        }
    }
}

fn input_key(key: &str, id: &str, version: u64) -> String {
    format!("input|{key}|{id}|{version}")
}

// Version 1 embedded the registry in each input key and did not escape
// separators. Refuse ambiguous historical data before allowing further votes.
fn legacy_input_key(encoded: &str) -> io::Result<String> {
    let invalid = || {
        refusal(
            "validator_signer_state_invalid",
            "ambiguous or malformed historical owned input key",
        )
    };
    let mut fields = encoded.split('|');
    let (Some("in"), Some(key), Some(_registry), Some(id), Some(version), None) = (
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
        fields.next(),
    ) else {
        return Err(invalid());
    };
    if key.is_empty()
        || version.is_empty()
        || !version.bytes().all(|byte| byte.is_ascii_digit())
        || (version.len() > 1 && version.starts_with('0'))
    {
        return Err(invalid());
    }
    Ok(input_key(key, id, version.parse().map_err(|_| invalid())?))
}

fn parse<T: serde::de::DeserializeOwned>(payload: &str, what: &str) -> io::Result<T> {
    serde_json::from_str(payload).map_err(|error| malformed(format!("{what} payload: {error}")))
}

fn same_bytes(encoded: Vec<u8>, message: &[u8]) -> io::Result<()> {
    if encoded != message {
        return Err(malformed(
            "the payload does not encode to the message to be signed",
        ));
    }
    Ok(())
}

fn inputs(refs: &[postfiat_types::OwnedObjectRef]) -> Vec<(String, u64)> {
    refs.iter()
        .map(|input| (input.id.clone(), input.version))
        .collect()
}

fn decode(context: &[u8], message: &[u8], payload: &str) -> io::Result<Claim> {
    use postfiat_execution as execution;
    use postfiat_types as types;
    let order_hash = |domain: &str| hash_hex(domain, message);
    if context == execution::OWNED_TRANSFER_CONTEXT {
        let order: types::OwnedTransferOrder = parse(payload, "owned transfer")?;
        same_bytes(execution::owned_transfer_signing_bytes(&order), message)?;
        return Ok(Claim::Order {
            chain_id: order.domain.chain_id.clone(),
            genesis_hash: order.domain.genesis_hash.clone(),
            inputs: inputs(&order.inputs),
            identity: order_hash("postfiat.owned-order-hash.v2"),
            lock: None,
        });
    }
    if context == execution::OWNED_UNWRAP_CONTEXT {
        let order: types::OwnedUnwrapOrder = parse(payload, "owned unwrap")?;
        same_bytes(execution::owned_unwrap_signing_bytes(&order), message)?;
        return Ok(Claim::Order {
            chain_id: order.domain.chain_id.clone(),
            genesis_hash: order.domain.genesis_hash.clone(),
            inputs: inputs(&order.inputs),
            identity: order_hash("postfiat.owned-unwrap-order-hash.v2"),
            lock: None,
        });
    }
    if context == execution::OWNED_TRANSFER_CONTEXT_V3 {
        let order: types::OwnedTransferOrderV3 = parse(payload, "FastPay transfer")?;
        same_bytes(execution::owned_transfer_v3_signing_bytes(&order), message)?;
        if order.recovery.lock_id != types::fastpay_transfer_lock_id_v1(&order) {
            return Err(malformed("the FastPay lock id is not the order's"));
        }
        return Ok(Claim::Order {
            chain_id: order.domain.chain_id.clone(),
            genesis_hash: order.domain.genesis_hash.clone(),
            inputs: inputs(&order.inputs),
            identity: order.recovery.lock_id.clone(),
            lock: Some((
                order.recovery.lock_id.clone(),
                execution::fastpay_transfer_order_digest_v3(&order),
            )),
        });
    }
    if context == execution::OWNED_UNWRAP_CONTEXT_V3 {
        let order: types::OwnedUnwrapOrderV3 = parse(payload, "FastPay unwrap")?;
        same_bytes(execution::owned_unwrap_v3_signing_bytes(&order), message)?;
        if order.recovery.lock_id != types::fastpay_unwrap_lock_id_v1(&order) {
            return Err(malformed("the FastPay lock id is not the order's"));
        }
        return Ok(Claim::Order {
            chain_id: order.domain.chain_id.clone(),
            genesis_hash: order.domain.genesis_hash.clone(),
            inputs: inputs(&order.inputs),
            identity: order.recovery.lock_id.clone(),
            lock: Some((
                order.recovery.lock_id.clone(),
                execution::fastpay_unwrap_order_digest_v3(&order),
            )),
        });
    }
    if context == execution::FASTPAY_APPLY_ACK_CONTEXT_V1 {
        let ack: types::FastPayApplyAckV1 = parse(payload, "FastPay apply acknowledgement")?;
        same_bytes(
            execution::fastpay_apply_ack_signing_bytes_v1(&ack)
                .map_err(|error| malformed(format!("{error:?}")))?,
            message,
        )?;
        return Ok(Claim::Ack {
            chain_id: ack.domain.chain_id.clone(),
            genesis_hash: ack.domain.genesis_hash.clone(),
            validator_id: ack.validator_id.clone(),
            lock_id: ack.lock_id.clone(),
            order_digest: ack.order_digest.clone(),
        });
    }
    if context == types::FASTPAY_FENCE_STATUS_CONTEXT_V2 {
        let status: types::FastPayFenceStatusV2 = parse(payload, "FastPay fence status")?;
        same_bytes(status.signing_bytes().map_err(malformed)?, message)?;
        let terminal = match &status.decision {
            None => None,
            Some(types::FastPayRecoveryDecisionV1::Confirmed { order_digest, .. }) => {
                Some(Terminal::Confirmed {
                    order_digest: order_digest.clone(),
                })
            }
            Some(types::FastPayRecoveryDecisionV1::Cancelled) => Some(Terminal::Cancelled),
        };
        return Ok(Claim::Fence {
            chain_id: status.chain_id.clone(),
            genesis_hash: status.genesis_hash.clone(),
            validator_id: status.validator_id.clone(),
            lock_id: status.lock_id.clone(),
            terminal,
            observed_height: status.observed_height,
        });
    }
    if context == types::FASTPAY_CANCEL_ATTESTATION_CONTEXT_V1 {
        let attestation: types::FastPayCancelAttestationV1 =
            parse(payload, "FastPay cancel attestation")?;
        same_bytes(attestation.signing_bytes().map_err(malformed)?, message)?;
        return Ok(Claim::CancelAttestation {
            chain_id: attestation.domain.chain_id.clone(),
            genesis_hash: attestation.domain.genesis_hash.clone(),
            validator_id: attestation.validator_id.clone(),
            lock_id: attestation.lock_id.clone(),
            inputs: inputs(&attestation.inputs),
        });
    }
    Err(malformed("not a FastPay signing context"))
}

/// The FastPay record's key for one signing key: a short digest of it.
pub(super) fn key_tag(public: &ValidatorPublicKey) -> io::Result<String> {
    let digest = hash_hex(
        "postfiat.validator-signer.fastpay-key.v1",
        &hex_to_bytes(&public.public_key_hex).map_err(malformed)?,
    );
    Ok(digest[..32].to_string())
}

impl SignerGuard {
    /// Records every owned input version the node's lock table
    /// (`owned_locks.json` and `owned_locks.wal`, keyed
    /// `<object id>:<version>:<registry id>`) holds, for each vote key, as if
    /// this signer had voted, so a key that signed FastPay before it moved to
    /// the signer cannot be asked for a conflicting vote afterwards. Add-only:
    /// an entry already recorded is kept, one recorded for another order
    /// refuses the whole import before anything is written.
    pub(crate) fn import_owned_locks(
        &self,
        vote_keys: &[ValidatorPublicKey],
        locks: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<ImportCount> {
        let mut ledger = self.lanes()?;
        let mut fresh = BTreeMap::new();
        let mut read = 0;
        for public in vote_keys {
            let key = key_tag(public)?;
            for (lock, identity) in locks {
                let identity = identity
                    .as_str()
                    .ok_or_else(|| malformed(format!("owned lock `{lock}` is not a string")))?;
                let mut parts = lock.rsplitn(3, ':');
                let (Some(_registry), Some(version), Some(id)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    return Err(malformed(format!(
                        "owned lock `{lock}` is not id:version:registry"
                    )));
                };
                let version: u64 = version.parse().map_err(malformed)?;
                read += 1;
                let key = input_key(&key, id, version);
                match ledger.get(&key).or_else(|| fresh.get(&key)) {
                    Some(existing) if existing != identity => {
                        return Err(refusal(
                            "validator_signer_state_invalid",
                            "an imported owned lock names another order for the same input version",
                        ))
                    }
                    Some(_) => {}
                    None => {
                        fresh.insert(key, identity.to_string());
                    }
                }
            }
        }
        let fresh: Vec<_> = fresh.into_iter().collect();
        let added = fresh.len();
        for chunk in fresh.chunks(MAX_ENTRIES_PER_RECORD) {
            self.append_lanes(&mut ledger, chunk.to_vec())?;
        }
        Ok(ImportCount { read, added })
    }

    /// The FastPay counterpart of `reserve`: decides from the record and,
    /// when the request adds to it, appends and syncs before returning, so
    /// the caller signs only what is durably recorded.
    pub(crate) fn reserve_fastpay(
        &self,
        public: &ValidatorPublicKey,
        context: &[u8],
        message: &[u8],
        payload: Option<&str>,
    ) -> io::Result<()> {
        if public.algorithm_id == postfiat_types::validator_profile::EMERGENCY.algorithm_id() {
            return Err(refusal(
                "validator_signer_scheme_refused",
                "the emergency validator key cannot sign FastPay messages",
            ));
        }
        let payload = payload.ok_or_else(|| {
            refusal(
                "validator_signer_payload_missing",
                "a FastPay signature needs the typed message as payload_json",
            )
        })?;
        let claim = decode(context, message, payload)?;
        let (chain_id, genesis_hash) = match &claim {
            Claim::Order {
                chain_id,
                genesis_hash,
                ..
            }
            | Claim::Ack {
                chain_id,
                genesis_hash,
                ..
            }
            | Claim::Fence {
                chain_id,
                genesis_hash,
                ..
            }
            | Claim::CancelAttestation {
                chain_id,
                genesis_hash,
                ..
            } => (chain_id, genesis_hash),
        };
        if *chain_id != self.domain.chain_id || *genesis_hash != self.domain.genesis_hash {
            return Err(refusal(
                "validator_signer_domain_refused",
                "request names a chain id or genesis hash this guard does not sign for",
            ));
        }
        let key = key_tag(public)?;
        let double_sign = |detail: String| refusal("validator_signer_double_sign", detail);
        let mut ledger = self.lanes()?;
        let mut new = Vec::new();
        let cancelled = |ledger: &FastPayLedger, lock_id: &str| {
            ledger
                .get(&format!("term|{key}|{lock_id}"))
                .is_some_and(|terminal| terminal == "cancelled")
        };
        match claim {
            Claim::Order {
                inputs,
                identity,
                lock,
                ..
            } => {
                if inputs.is_empty()
                    || inputs.len()
                        > postfiat_types::FastPayProfileRules::COMPACT.input_limit(
                            public.algorithm_id
                                == postfiat_types::validator_profile::ACTIVE.algorithm_id(),
                        )
                {
                    return Err(malformed(
                        "an order needs between one and the protocol's maximum inputs",
                    ));
                }
                if let Some((lock_id, order_digest)) = &lock {
                    if cancelled(&ledger, lock_id) {
                        return Err(double_sign(format!(
                            "lock {lock_id} was signed cancelled; no new vote"
                        )));
                    }
                    let order_key = format!("ord|{key}|{lock_id}");
                    match ledger.get(&order_key) {
                        Some(existing) if existing != order_digest => {
                            return Err(double_sign(format!(
                                "lock {lock_id} is recorded with another order digest"
                            )))
                        }
                        Some(_) => {}
                        None => new.push((order_key, order_digest.clone())),
                    }
                }
                for (id, version) in inputs {
                    let input_key = input_key(&key, &id, version);
                    match ledger.get(&input_key) {
                        Some(existing) if *existing != identity => {
                            return Err(double_sign(format!(
                                "input {id} v{version} already has a vote for another order"
                            )))
                        }
                        Some(_) => {}
                        None => {
                            if new.iter().any(|(k, _)| *k == input_key) {
                                return Err(malformed("an order names one input twice"));
                            }
                            new.push((input_key, identity.clone()));
                        }
                    }
                }
            }
            Claim::Ack {
                validator_id,
                lock_id,
                order_digest,
                ..
            } => {
                if validator_id != public.node_id {
                    return Err(malformed("the acknowledgement names another validator"));
                }
                if cancelled(&ledger, &lock_id) {
                    return Err(double_sign(format!(
                        "lock {lock_id} was signed cancelled; no acknowledgement"
                    )));
                }
                if let Some(voted) = ledger.get(&format!("ord|{key}|{lock_id}")) {
                    if *voted != order_digest {
                        return Err(double_sign(format!(
                            "lock {lock_id} acknowledges an order this key did not vote for"
                        )));
                    }
                }
            }
            Claim::Fence {
                validator_id,
                lock_id,
                terminal,
                observed_height,
                ..
            } => {
                if validator_id != public.node_id {
                    return Err(malformed("the status names another validator"));
                }
                let terminal_key = format!("term|{key}|{lock_id}");
                let height_key = format!("termh|{key}|{lock_id}");
                match terminal {
                    Some(terminal) => {
                        let encoded = terminal.encode();
                        match ledger.get(&terminal_key) {
                            Some(existing) if *existing != encoded => {
                                return Err(double_sign(format!(
                                    "lock {lock_id} was signed with another terminal answer"
                                )))
                            }
                            Some(_) => {}
                            None => new.push((terminal_key, encoded)),
                        }
                        if let Terminal::Confirmed { order_digest } = &terminal {
                            if let Some(voted) = ledger.get(&format!("ord|{key}|{lock_id}")) {
                                if voted != order_digest {
                                    return Err(double_sign(format!(
                                        "lock {lock_id} confirms an order this key did not vote for"
                                    )));
                                }
                            }
                        }
                        let lowest = ledger
                            .get(&height_key)
                            .map(|height| height.parse::<u64>().map_err(malformed))
                            .transpose()?;
                        if lowest.is_none_or(|lowest| observed_height < lowest) {
                            new.push((height_key, observed_height.to_string()));
                        }
                    }
                    None => {
                        if let Some(terminal_height) = ledger.get(&height_key) {
                            let terminal_height: u64 =
                                terminal_height.parse().map_err(malformed)?;
                            if observed_height >= terminal_height {
                                return Err(double_sign(format!(
                                    "lock {lock_id} was signed terminal at height {terminal_height}"
                                )));
                            }
                        }
                    }
                }
            }
            Claim::CancelAttestation {
                validator_id,
                lock_id,
                inputs,
                ..
            } => {
                if validator_id != public.node_id {
                    return Err(malformed("the cancel attestation names another validator"));
                }
                if inputs.is_empty()
                    || inputs.len()
                        > postfiat_types::FastPayProfileRules::COMPACT.input_limit(
                            public.algorithm_id
                                == postfiat_types::validator_profile::ACTIVE.algorithm_id(),
                        )
                {
                    return Err(malformed(
                        "a cancel attestation needs between one and the protocol's maximum inputs",
                    ));
                }
                for (id, version) in inputs {
                    let input_key = input_key(&key, &id, version);
                    match ledger.get(&input_key) {
                        Some(existing) if *existing != lock_id => {
                            return Err(double_sign(format!(
                                "input {id} v{version} already has a vote for another order"
                            )))
                        }
                        Some(_) => {}
                        None => {
                            if new.iter().any(|(k, _)| *k == input_key) {
                                return Err(malformed(
                                    "a cancel attestation names one input twice",
                                ));
                            }
                            new.push((input_key, lock_id.clone()));
                        }
                    }
                }
            }
        }
        if new.is_empty() {
            return Ok(());
        }
        if new.len() > MAX_FASTPAY_ENTRIES_PER_REQUEST {
            return Err(malformed(format!(
                "one request may add at most {MAX_FASTPAY_ENTRIES_PER_REQUEST} record entries"
            )));
        }
        self.append_lanes(&mut ledger, new)
    }
}
