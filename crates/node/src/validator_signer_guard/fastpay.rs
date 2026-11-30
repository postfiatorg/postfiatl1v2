//! The signer's own FastPay and owned-lane record: what this key has already
//! signed for each owned input version and each FastPay lock, kept in an
//! append-only file beside the consensus guard state and written before the
//! signature is made.
//!
//! The rule mirrors the node's lock table (`reserve_owned_input_locks` in
//! `consensus_artifacts.rs`): for one owned input `(object id, version,
//! registry id)` the key signs at most one order. Owned-lane v2 transfers and
//! unwraps and FastPay v3 transfers and unwraps share one table, so a transfer
//! and an unwrap cannot both get a vote for the same input version. An order
//! is identified as the node identifies it: a v2 order by its order hash, a v3
//! order by its lock id, which the signer recomputes from the order.
//!
//! The node has no equivalent rule for apply acknowledgements and fence
//! statuses: it derives them from its certified ledger. The signer keeps them
//! consistent per lock: one terminal answer (confirmed with one order and
//! certificate digest and one terminal-state digest, or cancelled), the order
//! digest of a confirmation equal to the order this key voted for, no new vote
//! for a lock it has signed cancelled, and no "not terminal" status at or
//! above a height where it signed the lock terminal.
//!
//! The signer cannot check these from the signed bytes alone, so the request
//! carries the typed message as JSON (`payload_json`). The signer re-encodes it
//! with the node's own encoder and refuses unless the bytes are identical.

use super::*;
use std::collections::HashMap;

const SCHEMA: &str = "postfiat.validator-signer.fastpay.v1";
pub(super) const FASTPAY_WAL: &str = "fastpay.wal";
/// One FastPay record holds at most this many entries (a v3 order is bounded
/// by its input count; the node allows far fewer).
const MAX_ENTRIES_PER_RECORD: usize = 4_096;
const MAX_RECORD_BYTES: usize = 1024 * 1024;

/// Record entries: `(key, value)`.
type Entries = Vec<(String, String)>;

pub(crate) fn is_fastpay_context(context: &[u8]) -> bool {
    [
        postfiat_execution::OWNED_TRANSFER_CONTEXT,
        postfiat_execution::OWNED_UNWRAP_CONTEXT,
        postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
        postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
        postfiat_execution::FASTPAY_APPLY_ACK_CONTEXT_V1,
        postfiat_types::FASTPAY_FENCE_STATUS_CONTEXT_V2,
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

fn record_digest(entries: &[(String, String)]) -> io::Result<String> {
    Ok(hash_hex(
        SCHEMA,
        &serde_json::to_vec(entries).map_err(malformed)?,
    ))
}

/// The append-only file and its entries in memory.
pub(super) struct FastPayLedger {
    file: File,
    entries: HashMap<String, String>,
}

impl FastPayLedger {
    /// Opens (or creates) `<guard>/fastpay.wal` under the guard's exclusive
    /// lock. A final line without its newline was never followed by a
    /// signature (the append is synced before signing) and is cut off; any
    /// other unreadable or tampered line refuses to open.
    pub(super) fn open(directory: &Path) -> io::Result<Self> {
        let path = directory.join(FASTPAY_WAL);
        let mut file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)?;
        owned_private(&file.metadata()?, false)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let committed = match bytes.iter().rposition(|byte| *byte == b'\n') {
            Some(last) => last + 1,
            None => 0,
        };
        if committed < bytes.len() {
            file.set_len(committed as u64)?;
            file.sync_all()?;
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
            if record.schema != SCHEMA || record.digest != record_digest(&record.entries)? {
                return Err(refusal(
                    "validator_signer_state_invalid",
                    format!("{FASTPAY_WAL} line {} fails its checksum", index + 1),
                ));
            }
            for (key, value) in record.entries {
                match entries.get(&key) {
                    Some(existing) if existing != &value => {
                        return Err(refusal(
                            "validator_signer_state_invalid",
                            format!("{FASTPAY_WAL} holds two values for `{key}`"),
                        ))
                    }
                    _ => {
                        entries.insert(key, value);
                    }
                }
            }
        }
        Ok(Self { file, entries })
    }

    fn get(&self, key: &str) -> Option<&String> {
        self.entries.get(key)
    }

    /// Encodes one record, refusing (without writing) one that is too large.
    fn encode(new: Entries) -> io::Result<(Vec<u8>, Entries)> {
        if new.len() > MAX_ENTRIES_PER_RECORD {
            return Err(malformed("too many FastPay entries in one request"));
        }
        let record = Record {
            schema: SCHEMA.to_string(),
            digest: record_digest(&new)?,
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
    fn append(&mut self, line: &[u8], entries: Entries) -> io::Result<()> {
        self.file.write_all(line)?;
        self.file.sync_data()?;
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
        registry_id: String,
        inputs: Vec<(String, u64)>,
        identity: String,
        /// v3 only: the lock id and the order digest.
        lock: Option<(String, String)>,
    },
    /// An apply acknowledgement or a fence status.
    Status {
        chain_id: String,
        genesis_hash: String,
        validator_id: String,
        lock_id: String,
        /// `None`: not terminal at `observed_height`.
        terminal: Option<Terminal>,
        observed_height: Option<u64>,
    },
}

#[derive(Clone, PartialEq, Eq)]
enum Terminal {
    Confirmed {
        order_digest: String,
        certificate_digest: String,
        terminal_digest: String,
    },
    Cancelled {
        terminal_digest: Option<String>,
    },
}

impl Terminal {
    fn encode(&self) -> String {
        match self {
            Self::Confirmed {
                order_digest,
                certificate_digest,
                terminal_digest,
            } => format!("confirmed|{order_digest}|{certificate_digest}|{terminal_digest}"),
            Self::Cancelled { terminal_digest } => {
                format!("cancelled|{}", terminal_digest.as_deref().unwrap_or(""))
            }
        }
    }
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
            registry_id: order.domain.registry_id.clone(),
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
            registry_id: order.domain.registry_id.clone(),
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
            registry_id: order.domain.registry_id.clone(),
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
            registry_id: order.domain.registry_id.clone(),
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
        return Ok(Claim::Status {
            chain_id: ack.domain.chain_id.clone(),
            genesis_hash: ack.domain.genesis_hash.clone(),
            validator_id: ack.validator_id.clone(),
            lock_id: ack.lock_id.clone(),
            terminal: Some(Terminal::Confirmed {
                order_digest: ack.order_digest.clone(),
                certificate_digest: ack.certificate_digest.clone(),
                terminal_digest: ack.terminal_state_digest.clone(),
            }),
            observed_height: None,
        });
    }
    if context == types::FASTPAY_FENCE_STATUS_CONTEXT_V2 {
        let status: types::FastPayFenceStatusV2 = parse(payload, "FastPay fence status")?;
        same_bytes(status.signing_bytes().map_err(malformed)?, message)?;
        let terminal = match &status.decision {
            None => None,
            Some(types::FastPayRecoveryDecisionV1::Confirmed {
                order_digest,
                certificate_digest,
            }) => Some(Terminal::Confirmed {
                order_digest: order_digest.clone(),
                certificate_digest: certificate_digest.clone(),
                terminal_digest: status
                    .fence_digest
                    .clone()
                    .ok_or_else(|| malformed("a confirmed fence status needs its digest"))?,
            }),
            Some(types::FastPayRecoveryDecisionV1::Cancelled) => Some(Terminal::Cancelled {
                terminal_digest: status.fence_digest.clone(),
            }),
        };
        return Ok(Claim::Status {
            chain_id: status.chain_id.clone(),
            genesis_hash: status.genesis_hash.clone(),
            validator_id: status.validator_id.clone(),
            lock_id: status.lock_id.clone(),
            terminal,
            observed_height: Some(status.observed_height),
        });
    }
    Err(malformed("not a FastPay signing context"))
}

/// The FastPay record's key for one signing key: a short digest of it.
fn key_tag(public: &ValidatorPublicKey) -> io::Result<String> {
    let digest = hash_hex(
        "postfiat.validator-signer.fastpay-key.v1",
        &hex_to_bytes(&public.public_key_hex).map_err(malformed)?,
    );
    Ok(digest[..32].to_string())
}

impl SignerGuard {
    /// At initialization: records every owned input version the node's lock
    /// table (`owned_locks.json` and `owned_locks.wal`, keyed
    /// `<object id>:<version>:<registry id>`) holds, for each vote key, as if
    /// this signer had voted, so a key that signed FastPay before it moved to
    /// the signer cannot be asked for a conflicting vote afterwards.
    pub(crate) fn import_owned_locks(
        &mut self,
        vote_keys: &[ValidatorPublicKey],
        locks: &serde_json::Map<String, serde_json::Value>,
    ) -> io::Result<usize> {
        let ledger = self.fastpay.as_mut().ok_or_else(|| {
            refusal(
                "validator_signer_state_unavailable",
                "the FastPay record is not open",
            )
        })?;
        let mut entries = Vec::new();
        for public in vote_keys {
            let key = key_tag(public)?;
            for (lock, identity) in locks {
                let identity = identity
                    .as_str()
                    .ok_or_else(|| malformed(format!("owned lock `{lock}` is not a string")))?;
                let mut parts = lock.rsplitn(3, ':');
                let (Some(registry), Some(version), Some(id)) =
                    (parts.next(), parts.next(), parts.next())
                else {
                    return Err(malformed(format!(
                        "owned lock `{lock}` is not id:version:registry"
                    )));
                };
                let version: u64 = version.parse().map_err(malformed)?;
                entries.push((
                    format!("in|{key}|{registry}|{id}|{version}"),
                    identity.to_string(),
                ));
            }
        }
        let imported = entries.len();
        for chunk in entries.chunks(MAX_ENTRIES_PER_RECORD / 2) {
            let fresh = chunk
                .iter()
                .filter(|(key, value)| match ledger.get(key) {
                    Some(existing) if existing != value => true,
                    Some(_) => false,
                    None => true,
                })
                .cloned()
                .collect::<Vec<_>>();
            if fresh.iter().any(|(key, _)| ledger.get(key).is_some()) {
                return Err(refusal(
                    "validator_signer_state_invalid",
                    "an imported owned lock conflicts with the signer's record",
                ));
            }
            if fresh.is_empty() {
                continue;
            }
            let (line, entries) = FastPayLedger::encode(fresh)?;
            ledger.append(&line, entries)?;
        }
        Ok(imported)
    }

    /// The FastPay counterpart of `reserve`: decides from the record and,
    /// when the request adds to it, appends and syncs before returning, so
    /// the caller signs only what is durably recorded.
    pub(crate) fn reserve_fastpay(
        &mut self,
        public: &ValidatorPublicKey,
        context: &[u8],
        message: &[u8],
        payload: Option<&str>,
    ) -> io::Result<()> {
        if self.poisoned {
            return Err(refusal(
                "validator_signer_state_unavailable",
                "a persistence failure requires operator inspection and restart",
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
            | Claim::Status {
                chain_id,
                genesis_hash,
                ..
            } => (chain_id, genesis_hash),
        };
        if *chain_id != self.state.domain.chain_id
            || *genesis_hash != self.state.domain.genesis_hash
        {
            return Err(refusal(
                "validator_signer_domain_refused",
                "request names a chain id or genesis hash this guard does not sign for",
            ));
        }
        let key = key_tag(public)?;
        let double_sign = |detail: String| refusal("validator_signer_double_sign", detail);
        let ledger = self.fastpay.as_mut().ok_or_else(|| {
            refusal(
                "validator_signer_state_unavailable",
                "the FastPay record is not open",
            )
        })?;
        let mut new = Vec::new();
        match claim {
            Claim::Order {
                registry_id,
                inputs,
                identity,
                lock,
                ..
            } => {
                if inputs.is_empty() {
                    return Err(malformed("an order needs inputs"));
                }
                if let Some((lock_id, order_digest)) = &lock {
                    if let Some(terminal) = ledger.get(&format!("term|{key}|{lock_id}")) {
                        if terminal.starts_with("cancelled|") {
                            return Err(double_sign(format!(
                                "lock {lock_id} was signed cancelled; no new vote"
                            )));
                        }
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
                    let input_key = format!("in|{key}|{registry_id}|{id}|{version}");
                    match ledger.get(&input_key) {
                        Some(existing) if *existing != identity => {
                            return Err(double_sign(format!(
                                "input {id} v{version} already has a vote for another order"
                            )))
                        }
                        Some(_) => {}
                        None => {
                            if !new.iter().any(|(k, _)| *k == input_key) {
                                new.push((input_key, identity.clone()));
                            } else {
                                return Err(malformed("an order names one input twice"));
                            }
                        }
                    }
                }
            }
            Claim::Status {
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
                        if let Terminal::Confirmed { order_digest, .. } = &terminal {
                            if let Some(voted) = ledger.get(&format!("ord|{key}|{lock_id}")) {
                                if voted != order_digest {
                                    return Err(double_sign(format!(
                                        "lock {lock_id} confirms an order this key did not vote for"
                                    )));
                                }
                            }
                        }
                        if let Some(height) = observed_height {
                            if ledger.get(&height_key).is_none() {
                                new.push((height_key, height.to_string()));
                            }
                        }
                    }
                    None => {
                        let height = observed_height
                            .ok_or_else(|| malformed("a not-terminal answer needs its height"))?;
                        if let Some(terminal_height) = ledger.get(&height_key) {
                            let terminal_height: u64 =
                                terminal_height.parse().map_err(malformed)?;
                            if height >= terminal_height {
                                return Err(double_sign(format!(
                                    "lock {lock_id} was signed terminal at height {terminal_height}"
                                )));
                            }
                        }
                    }
                }
            }
        }
        if new.is_empty() {
            return Ok(());
        }
        let (line, entries) = FastPayLedger::encode(new)?;
        if let Err(error) = ledger.append(&line, entries) {
            self.poisoned = true;
            return Err(refusal("validator_signer_state_unavailable", error));
        }
        Ok(())
    }
}
