//! Signer-owned, persist-before-sign round floors. Never restore or delete this
//! state while its keys remain usable. The RPC user must not be able to write it.
//!
//! Two records live in the guard directory, each behind its own lock so that
//! consensus signing never waits on a FastPay or FastSwap disk sync:
//! `state.json` (consensus round marks, replaced atomically) and `lanes.wal`
//! (FastPay, owned-lane and FastSwap entries, appended). Transport and Task
//! Node binding signatures take neither lock.
use super::*;
use postfiat_ordering_fast::{
    consensus_v2_proposal_signing_bytes, consensus_v2_timeout_vote_signing_bytes,
    consensus_v2_vote_signing_bytes, CONSENSUS_V2_PROPOSAL_CONTEXT,
    CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, CONSENSUS_V2_VOTE_CONTEXT,
};
use postfiat_types::{
    ConsensusV2BlockRef, ConsensusV2Domain, ConsensusV2Phase, ConsensusV2Proposal,
    ConsensusV2QcRef, ConsensusV2Round, ConsensusV2Signature, ConsensusV2TimeoutVote,
    ConsensusV2Vote,
};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::{Mutex, MutexGuard};

const MAX_STATE_BYTES: u64 = 1024 * 1024;
const MAX_FAMILIES: usize = 512;
const SCHEMA: &str = "postfiat.validator-signer.guard.v2";
/// Height (and view) steps the signer lets consensus requests advance:
/// the allowance refills at this rate per second of wall-clock time, up to
/// `ALLOWANCE_CAP` steps. A chain slower than this many blocks a second never
/// meets the limit; a validator back from a downtime shorter than
/// `ALLOWANCE_CAP / ALLOWANCE_STEPS_PER_SECOND` seconds catches up at once.
/// One request cannot push the floor out of reach (`--lower-marks` repairs
/// one that was pushed).
pub(crate) const ALLOWANCE_STEPS_PER_SECOND: u64 = 8;
pub(crate) const ALLOWANCE_CAP: u64 = ALLOWANCE_STEPS_PER_SECOND * 3_600;
/// The mark an import or a lowering writes: no real message digest equals
/// it, so the marked round itself is refused and every later round allowed.
const IMPORTED_MARK_DOMAIN: &str = "postfiat.validator-signer.imported-mark.v1";
const LOWERED_JOURNAL: &str = "lowered.journal";

fn check_genesis_domain(domain: &GuardDomain, genesis: &postfiat_types::Genesis) -> io::Result<()> {
    if genesis.chain_id != domain.chain_id
        || postfiat_execution::genesis_hash(genesis) != domain.genesis_hash
    {
        return Err(refusal(
            "validator_signer_state_domain_mismatch",
            "the genesis file is not the genesis of the guard's chain id and genesis hash",
        ));
    }
    Ok(())
}

fn fastpay_activation_of(genesis: &postfiat_types::Genesis) -> Option<u64> {
    genesis
        .root_account_hash
        .and(genesis.fastpay_compact_recovery_activation_height)
}

fn refusal(code: &str, detail: impl std::fmt::Display) -> io::Error {
    io::Error::other(format!("{code}: {detail}"))
}
fn malformed(detail: impl std::fmt::Display) -> io::Error {
    refusal("validator_signer_message_invalid", detail)
}
fn unavailable() -> io::Error {
    refusal(
        "validator_signer_state_unavailable",
        "a persistence failure requires operator inspection and restart",
    )
}

/// Unit tests only: inject a failing disk sync, count syncs, and set the
/// clock. Production builds have no such hooks.
#[cfg(test)]
pub(super) mod faults {
    use std::cell::Cell;
    thread_local! {
        pub(crate) static FAIL_SYNC: Cell<bool> = const { Cell::new(false) };
        pub(crate) static SYNCS: Cell<u64> = const { Cell::new(0) };
        pub(crate) static NOW_MS: Cell<Option<u64>> = const { Cell::new(None) };
    }
}

/// Every durable write of the guard goes through here: the caller signs only
/// after it returns `Ok`.
fn sync_file(file: &File, data_only: bool) -> io::Result<()> {
    #[cfg(test)]
    {
        if faults::FAIL_SYNC.with(std::cell::Cell::get) {
            return Err(io::Error::other("injected sync failure"));
        }
        faults::SYNCS.with(|syncs| syncs.set(syncs.get() + 1));
    }
    if data_only {
        file.sync_data()
    } else {
        file.sync_all()
    }
}

fn sync_directory(directory: &Path) -> io::Result<()> {
    sync_file(&File::open(directory)?, false)
}

fn now_ms() -> u64 {
    #[cfg(test)]
    if let Some(now) = faults::NOW_MS.with(std::cell::Cell::get) {
        return now;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}

fn imported_mark() -> String {
    hash_hex(IMPORTED_MARK_DOMAIN, b"")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mark {
    height: u64,
    view: u64,
    message: String,
}

/// The consensus allowance: `milli_steps / 1000` steps left at `at_ms`.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Allowance {
    milli_steps: u64,
    at_ms: u64,
}

impl Allowance {
    fn full(now: u64) -> Self {
        Self {
            milli_steps: ALLOWANCE_CAP * 1_000,
            at_ms: now,
        }
    }
    fn at(self, now: u64) -> Self {
        let elapsed = now.saturating_sub(self.at_ms);
        Self {
            milli_steps: self
                .milli_steps
                .saturating_add(elapsed.saturating_mul(ALLOWANCE_STEPS_PER_SECOND))
                .min(ALLOWANCE_CAP * 1_000),
            at_ms: now.max(self.at_ms),
        }
    }
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct State {
    schema: String,
    keys: Vec<String>,
    /// The one chain domain this guard signs for; any other is refused, so a
    /// caller cannot open new families or set floors for invented chains.
    domain: GuardDomain,
    /// The operator's floor: every consensus request below this height is
    /// refused as stale. Set at initialization; a restart may only raise it.
    min_height: Option<u64>,
    families: BTreeMap<String, Mark>,
    /// `lanes.wal` was created (at initialization, or once by the first
    /// start of this version on an older guard). From then on a missing
    /// `lanes.wal` refuses to open instead of starting an empty record.
    #[serde(default, skip_serializing_if = "is_false")]
    lanes_record: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    allowance: Option<Allowance>,
}

impl State {
    /// The highest consensus round this guard has marked or floored.
    fn top(&self) -> (u64, u64) {
        let floor = self.min_height.map(|height| (height - 1, u64::MAX));
        let marked = self
            .families
            .values()
            .map(|mark| (mark.height, mark.view))
            .max();
        match (floor, marked) {
            (Some(floor), Some(marked)) => floor.max(marked),
            (Some(round), None) | (None, Some(round)) => round,
            (None, None) => (0, 0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct GuardDomain {
    pub(super) chain_id: String,
    pub(super) genesis_hash: String,
}

fn valid_domain(chain_id: &str, genesis_hash: &str) -> bool {
    !chain_id.is_empty()
        && chain_id.len() <= 256
        && !chain_id.chars().any(char::is_control)
        && genesis_hash.len() == 96
        && genesis_hash
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SealedState {
    state: State,
    digest: String,
}

/// Unit tests only: a test creates its own `0700` root and registers it, so
/// the ancestor walk ends there instead of judging whatever `TMPDIR` lies
/// under. Production builds have no such hook.
#[cfg(test)]
pub(super) mod test_roots {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    static ROOTS: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    pub(crate) fn register(root: &Path) {
        let root = root.canonicalize().expect("test root");
        ROOTS.lock().expect("test roots").push(root);
    }
    /// True when `directory` lies in a registered root and `ancestor` is
    /// above that root; the root itself is still checked.
    pub(super) fn stops_above(directory: &Path, ancestor: &Path) -> bool {
        ROOTS.lock().expect("test roots").iter().any(|root| {
            directory.starts_with(root) && root.starts_with(ancestor) && root != ancestor
        })
    }
}

pub(super) struct SignerGuard {
    directory: PathBuf,
    _lock: File,
    /// Fixed at open; FastPay and FastSwap read it without the consensus lock.
    domain: GuardDomain,
    /// `--genesis-file`: the trusted genesis's compact recovery activation
    /// height (root-key profile only). Without it FastPay limits are the
    /// legacy ones (`FastPayProfileRules::LEGACY`).
    fastpay_activation: Option<u64>,
    consensus: Mutex<State>,
    /// FastPay, owned-lane and FastSwap record (`fastpay.rs`, `fastswap.rs`).
    lanes: Mutex<fastpay::FastPayLedger>,
    consensus_poisoned: AtomicBool,
    lanes_poisoned: AtomicBool,
}

mod fastpay;
mod fastswap;
pub(crate) use fastpay::is_fastpay_context;
pub(crate) use fastswap::export_keys as fastswap_export_keys;
pub(crate) use fastswap::is_fastswap_context;
pub use fastswap::{
    FastSwapSignerExportSwapV1, FastSwapSignerExportV1, FastSwapSigningPayloadV1,
    FASTSWAP_SIGNER_EXPORT_SCHEMA_V1,
};

/// The consensus rounds a node recorded signing, as
/// `postfiat-node consensus-signer-export` writes them, for
/// `validator-signer-serve --import-consensus-marks`.
pub const CONSENSUS_SIGNER_EXPORT_SCHEMA_V1: &str = "postfiat-consensus-signer-export-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsensusSignerExportV1 {
    pub schema: String,
    pub validator_id: String,
    pub chain_id: String,
    pub genesis_hash: String,
    /// The node's committed height. Every round at or below it is refused
    /// in every family: the node may have signed there and kept no record
    /// (a vote on a stored block, a legacy timeout vote).
    pub committed_height: u64,
    /// The highest round the node recorded signing, per family.
    pub marks: Vec<ConsensusSignerMarkV1>,
}

impl ConsensusSignerExportV1 {
    /// Minimum `--to-height` allowed when lowering marks against this export:
    /// `max(committed_height + 1, max mark height)`. Returns `None` if
    /// `committed_height == u64::MAX`.
    pub fn lower_marks_floor(&self) -> Option<u64> {
        let committed_floor = self.committed_height.checked_add(1)?;
        let max_mark_height = self.marks.iter().map(|mark| mark.height).max().unwrap_or(0);
        Some(committed_floor.max(max_mark_height))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsensusSignerMarkV1 {
    /// `block_vote`, `block_proposal`, `block_timeout`, `v2_proposal`,
    /// `v2_prepare`, `v2_precommit` or `v2_timeout` (both phases).
    pub family: String,
    pub height: u64,
    pub view: u64,
}

/// The signing contexts and phases of one exported family name.
pub(crate) fn consensus_families(name: &str) -> Option<&'static [(&'static [u8], &'static str)]> {
    Some(match name {
        "block_vote" => &[(BLOCK_CERTIFICATE_SIGNATURE_CONTEXT, "legacy")],
        "block_proposal" => &[(BLOCK_PROPOSAL_SIGNATURE_CONTEXT, "legacy")],
        "block_timeout" => &[(BLOCK_TIMEOUT_SIGNATURE_CONTEXT, "legacy")],
        "v2_proposal" => &[(CONSENSUS_V2_PROPOSAL_CONTEXT, "proposal")],
        "v2_prepare" => &[(CONSENSUS_V2_VOTE_CONTEXT, "prepare")],
        "v2_precommit" => &[(CONSENSUS_V2_VOTE_CONTEXT, "precommit")],
        "v2_timeout" => &[
            (CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, "prepare"),
            (CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, "precommit"),
        ],
        _ => return None,
    })
}

/// Every family name, for a committed-height floor over all of them.
pub(crate) const CONSENSUS_FAMILY_NAMES: [&str; 7] = [
    "block_vote",
    "block_proposal",
    "block_timeout",
    "v2_proposal",
    "v2_prepare",
    "v2_precommit",
    "v2_timeout",
];

fn owned_private(metadata: &std::fs::Metadata, directory: bool) -> io::Result<()> {
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    if metadata.uid() != uid
        || metadata.mode() & 0o077 != 0
        || (directory && !metadata.is_dir())
        || (!directory && !metadata.is_file())
    {
        return Err(refusal(
            "validator_signer_state_permissions",
            "state must be an owner-only regular file/directory owned by the signer",
        ));
    }
    Ok(())
}

/// Checks the guard directory and its ancestors, and returns its canonical
/// path.
fn checked_directory(directory: &Path) -> io::Result<PathBuf> {
    owned_private(&std::fs::symlink_metadata(directory)?, true)?;
    let directory = directory.canonicalize()?;
    // Otherwise a different user could rename the guard directory through
    // a writable parent and substitute a fresh state at the configured path.
    // A root-owned sticky temporary directory protects its owned children.
    let uid = unsafe { libc::geteuid() }; // SAFETY: no preconditions.
    for parent in directory.ancestors().skip(1) {
        #[cfg(test)]
        if test_roots::stops_above(&directory, parent) {
            break;
        }
        let metadata = std::fs::metadata(parent)?;
        let safe_sticky = metadata.uid() == 0 && metadata.mode() & 0o1000 != 0;
        if (metadata.uid() != uid && metadata.uid() != 0)
            || (metadata.mode() & 0o022 != 0 && !safe_sticky)
        {
            return Err(refusal(
                "validator_signer_state_permissions",
                "state ancestor permits another user to replace custody",
            ));
        }
    }
    Ok(directory)
}

/// Takes the guard's exclusive lock; a running signer holds it.
fn take_lock(directory: &Path, create: bool) -> io::Result<File> {
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(create)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join("lock"))?;
    owned_private(&lock.metadata()?, false)?;
    lock.try_lock()
        .map_err(|error| refusal("validator_signer_state_locked", error))?;
    // Under the lock no writer is live: a `state.<pid>.<ns>.tmp` left by a
    // crash before its rename was never committed state.
    for entry in std::fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("state.") && name.ends_with(".tmp") {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(lock)
}

/// Reads and checks `state.json`.
fn read_state(directory: &Path) -> io::Result<State> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join("state.json"))?;
    owned_private(&file.metadata()?, false)?;
    let mut bytes = Vec::new();
    file.take(MAX_STATE_BYTES + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err(refusal("validator_signer_state_invalid", "state too large"));
    }
    let sealed: SealedState =
        serde_json::from_slice(&bytes).map_err(|e| refusal("validator_signer_state_invalid", e))?;
    let encoded = serde_json::to_vec(&sealed.state).map_err(malformed)?;
    if sealed.digest != hash_hex(SCHEMA, &encoded)
        || sealed.state.schema != SCHEMA
        || !valid_domain(
            &sealed.state.domain.chain_id,
            &sealed.state.domain.genesis_hash,
        )
        || sealed.state.min_height == Some(0)
        || sealed.state.families.len() > MAX_FAMILIES
        || sealed.state.families.iter().any(|(family, mark)| {
            family.len() != 96 || mark.message.len() != 96 || mark.height == 0
        })
    {
        return Err(refusal(
            "validator_signer_state_invalid",
            "checksum, key set or state shape differs",
        ));
    }
    Ok(sealed.state)
}

/// Writes `state` as `state.json` atomically and syncs file and directory.
fn write_state(directory: &Path, state: &State) -> io::Result<()> {
    let encoded = serde_json::to_vec(state).map_err(malformed)?;
    let bytes = serde_json::to_vec(&SealedState {
        state: state.clone(),
        digest: hash_hex(SCHEMA, &encoded),
    })
    .map_err(malformed)?;
    if bytes.len() as u64 > MAX_STATE_BYTES {
        return Err(refusal("validator_signer_state_invalid", "state too large"));
    }
    // The lock serializes writers. A stale temporary from a crash is never
    // read as state, nor does it replace the last committed state on open.
    let temporary = directory.join(format!(
        "state.{}.{}.tmp",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(malformed)?
            .as_nanos()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&temporary)?;
    file.write_all(&bytes)?;
    sync_file(&file, false)?;
    std::fs::rename(&temporary, directory.join("state.json"))?;
    sync_directory(directory)
}

/// What an import added and what it found already recorded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ImportCount {
    pub(crate) read: usize,
    pub(crate) added: usize,
}

impl SignerGuard {
    pub(super) fn available(&self) -> bool {
        !self.consensus_poisoned.load(AtomicOrdering::SeqCst)
            && !self.lanes_poisoned.load(AtomicOrdering::SeqCst)
    }

    fn consensus(&self) -> io::Result<MutexGuard<'_, State>> {
        if self.consensus_poisoned.load(AtomicOrdering::SeqCst) {
            return Err(unavailable());
        }
        self.consensus.lock().map_err(|_| unavailable())
    }

    fn lanes(&self) -> io::Result<MutexGuard<'_, fastpay::FastPayLedger>> {
        if self.lanes_poisoned.load(AtomicOrdering::SeqCst) {
            return Err(unavailable());
        }
        self.lanes.lock().map_err(|_| unavailable())
    }

    /// Appends one lane record; a failure poisons the lane record.
    fn append_lanes(
        &self,
        ledger: &mut fastpay::FastPayLedger,
        new: fastpay::Entries,
    ) -> io::Result<()> {
        let (line, entries) = fastpay::FastPayLedger::encode(new)?;
        if let Err(error) = ledger.append(&line, entries) {
            self.lanes_poisoned.store(true, AtomicOrdering::SeqCst);
            return Err(refusal("validator_signer_state_unavailable", error));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn open(
        directory: &Path,
        initialize: bool,
        keys: Vec<String>,
        domain: Option<GuardDomain>,
        min_height: Option<u64>,
    ) -> io::Result<Self> {
        Self::open_with_genesis(directory, initialize, keys, domain, min_height, None)
    }

    /// `open`, taking the FastPay rules from `genesis`, which must be the
    /// genesis of the guard's domain; it is checked before any state is
    /// created or changed.
    pub(super) fn open_with_genesis(
        directory: &Path,
        initialize: bool,
        mut keys: Vec<String>,
        domain: Option<GuardDomain>,
        min_height: Option<u64>,
        genesis: Option<&postfiat_types::Genesis>,
    ) -> io::Result<Self> {
        keys.sort();
        keys.dedup();
        if keys.is_empty() {
            return Err(refusal("validator_signer_state_invalid", "no signing keys"));
        }
        if min_height == Some(0)
            || domain
                .as_ref()
                .is_some_and(|d| !valid_domain(&d.chain_id, &d.genesis_hash))
        {
            return Err(refusal(
                "validator_signer_state_invalid",
                "the domain needs a chain id and a 96-hex genesis hash; a floor a nonzero height",
            ));
        }
        if initialize && domain.is_none() {
            return Err(refusal(
                "validator_signer_state_invalid",
                "--initialize-state needs --chain-id and --genesis-hash",
            ));
        }
        if let (true, Some(domain), Some(genesis)) = (initialize, &domain, genesis) {
            check_genesis_domain(domain, genesis)?;
        }
        if initialize {
            // An explicit first-use operation. Existing or missing restart state
            // is never silently reset. Do not keep this flag in a service unit.
            use std::os::unix::fs::DirBuilderExt;
            std::fs::DirBuilder::new().mode(0o700).create(directory)?;
        }
        let directory = checked_directory(directory)?;
        let lock = take_lock(&directory, initialize)?;
        let now = now_ms();
        let (mut state, ledger) = if initialize {
            let configured = domain.clone().expect("checked above");
            let ledger = fastpay::FastPayLedger::create(&directory)?;
            let state = State {
                schema: SCHEMA.into(),
                keys,
                domain: configured,
                min_height,
                families: BTreeMap::new(),
                lanes_record: true,
                allowance: Some(Allowance::full(now)),
            };
            write_state(&directory, &state)?;
            sync_directory(directory.parent().unwrap_or_else(|| Path::new(".")))?;
            (state, ledger)
        } else {
            let mut state = read_state(&directory)?;
            if state.keys != keys {
                return Err(refusal(
                    "validator_signer_state_invalid",
                    "checksum, key set or state shape differs",
                ));
            }
            if domain.is_some_and(|domain| domain != state.domain) {
                return Err(refusal(
                    "validator_signer_state_domain_mismatch",
                    "the guard state belongs to another chain id or genesis hash",
                ));
            }
            if let Some(genesis) = genesis {
                check_genesis_domain(&state.domain, genesis)?;
            }
            let ledger = if state.lanes_record {
                fastpay::FastPayLedger::open(&directory)?
            } else {
                // Once, on a guard an older version created: from now on a
                // missing record refuses to start.
                let ledger = fastpay::FastPayLedger::open_or_create(&directory)?;
                state.lanes_record = true;
                write_state(&directory, &state)?;
                ledger
            };
            if let Some(height) = min_height {
                // A restart may raise the floor, never lower it.
                if state.min_height.is_none_or(|floor| height > floor) {
                    state.min_height = Some(height);
                    write_state(&directory, &state)?;
                }
            }
            (state, ledger)
        };
        if state.allowance.is_none() {
            state.allowance = Some(Allowance::full(now));
        }
        Ok(Self {
            domain: state.domain.clone(),
            fastpay_activation: genesis.and_then(fastpay_activation_of),
            directory,
            _lock: lock,
            consensus: Mutex::new(state),
            lanes: Mutex::new(ledger),
            consensus_poisoned: AtomicBool::new(false),
            lanes_poisoned: AtomicBool::new(false),
        })
    }

    /// The highest consensus height this key has signed at (or was floored
    /// at by an import). A height far above the chain's tip means a caller
    /// pushed the floor out of reach.
    pub(super) fn highest_signed_height(&self) -> Option<u64> {
        let state = self.consensus.lock().ok()?;
        state.families.values().map(|mark| mark.height).max()
    }

    /// Takes the FastPay rules from `genesis`, which must be the genesis of
    /// the guard's domain.
    #[cfg(test)]
    pub(super) fn with_fastpay_genesis(
        mut self,
        genesis: &postfiat_types::Genesis,
    ) -> io::Result<Self> {
        check_genesis_domain(&self.domain, genesis)?;
        self.fastpay_activation = fastpay_activation_of(genesis);
        Ok(self)
    }

    /// FastPay rules at the next height this guard knows of (its highest
    /// signed round plus one, or its floor); `LEGACY` without a trusted
    /// genesis or height. The guard holds no trusted committed height (an
    /// imported export's committed height only raises the marks), so this
    /// can lead the chain by a block after an uncommitted proposal or lag it
    /// after missed rounds. Node admission checks the real tip, so the
    /// difference affects liveness, never block validity.
    pub(super) fn fastpay_rules(&self) -> io::Result<postfiat_types::FastPayProfileRules> {
        // Without an activation height the rules never change: no lookup.
        let Some(activation) = self.fastpay_activation else {
            return Ok(postfiat_types::FastPayProfileRules::LEGACY);
        };
        let floor = {
            let state = self.consensus()?;
            let mut floor = state.min_height;
            for mark in state.families.values() {
                let next = mark.height.checked_add(1).ok_or_else(|| {
                    refusal(
                        "validator_signer_state_invalid",
                        "a consensus mark is at the last height; no next height has FastPay rules",
                    )
                })?;
                floor = floor.max(Some(next));
            }
            floor
        };
        Ok(match floor {
            Some(height) => postfiat_types::FastPayProfileRules::at(Some(activation), height),
            None => postfiat_types::FastPayProfileRules::LEGACY,
        })
    }

    /// Entries in the lane record (`describe` and tests).
    pub(super) fn fastpay_entries(&self) -> usize {
        self.lanes.lock().map_or(0, |ledger| ledger.len())
    }

    fn persist(&self, state: &State) -> io::Result<()> {
        write_state(&self.directory, state)
    }

    /// Writes the node's recorded consensus rounds into the marks: each
    /// family is raised to its recorded round, and to the committed height,
    /// never lowered. The marked round itself is refused afterwards (the
    /// signer does not know the message the node signed there); every later
    /// round is allowed.
    pub(crate) fn import_consensus_marks(
        &self,
        vote: &[ValidatorPublicKey],
        proposal: &[ValidatorPublicKey],
        export: &ConsensusSignerExportV1,
    ) -> io::Result<ImportCount> {
        validate_consensus_export(export, &self.domain, vote)?;
        let mut state = self.consensus()?;
        let mut next = state.clone();
        let imported = imported_mark();
        let mut count = ImportCount::default();
        let mut rounds = Vec::new();
        if export.committed_height > 0 {
            for name in CONSENSUS_FAMILY_NAMES {
                rounds.push((name, export.committed_height, u64::MAX));
            }
        }
        for mark in &export.marks {
            rounds.push((mark.family.as_str(), mark.height, mark.view));
        }
        for (name, height, view) in rounds {
            let families = consensus_families(name)
                .ok_or_else(|| malformed(format!("unknown consensus family `{name}`")))?;
            for (context, phase) in families {
                let keys = match validator_signer_key_for_context(context) {
                    Some(ValidatorSignerKey::Proposal) => proposal,
                    _ => vote,
                };
                for public in keys.iter().filter(|key| key.node_id == export.validator_id) {
                    count.read += 1;
                    let slot = Slot {
                        chain_id: self.domain.chain_id.clone(),
                        genesis: self.domain.genesis_hash.clone(),
                        height,
                        view,
                        phase: (*phase).to_string(),
                    };
                    let public_bytes = hex_to_bytes(&public.public_key_hex).map_err(malformed)?;
                    let family = family_id(&public_bytes, context, &slot, phase)?;
                    let raise = next
                        .families
                        .get(&family)
                        .is_none_or(|old| (old.height, old.view) <= (height, view));
                    if raise {
                        if !next.families.contains_key(&family)
                            && next.families.len() >= MAX_FAMILIES
                        {
                            return Err(refusal(
                                "validator_signer_state_full",
                                "signing family limit reached; no history is discarded",
                            ));
                        }
                        next.families.insert(
                            family,
                            Mark {
                                height,
                                view,
                                message: imported.clone(),
                            },
                        );
                        count.added += 1;
                    }
                }
            }
        }
        if count.read == 0 {
            return Err(refusal(
                "validator_signer_import_empty",
                format!(
                    "the consensus export names validator `{}` and no family; nothing would be imported",
                    export.validator_id
                ),
            ));
        }
        if let Err(error) = self.persist(&next) {
            self.consensus_poisoned.store(true, AtomicOrdering::SeqCst);
            return Err(refusal("validator_signer_state_unavailable", error));
        }
        *state = next;
        Ok(count)
    }

    pub(super) fn reserve(
        &self,
        public: &ValidatorPublicKey,
        context: &[u8],
        message: &[u8],
    ) -> io::Result<()> {
        // Transport authentication has no consensus slot and cannot be used as
        // a vote/proposal signature under another ML-DSA context.
        // A Task Node binding proof has no consensus slot either; the signer
        // has already checked that the message is a current challenge.
        if context == TRANSPORT_AUTH_CONTEXT
            || context == TASKNODE_VALIDATOR_BINDING_CONTEXT
            || context == postfiat_types::validator_profile::LINK_ENVELOPE_CONTEXT
        {
            return Ok(());
        }
        // An attendance vote says "I verified this block" and nothing else:
        // two of them for one height cannot finalize anything, so there is no
        // slot. It must still be an attendance message for this guard's chain,
        // signed as the key's own validator.
        if context == postfiat_types::BLOCK_ATTENDANCE_SIGNATURE_CONTEXT {
            let scheme = postfiat_types::validator_profile::signer_scheme(&public.algorithm_id)
                .map_err(malformed)?;
            let message = if scheme == postfiat_crypto_provider::SignatureScheme::MlDsa65 {
                message
            } else {
                message
                    .strip_suffix(&[postfiat_types::compact_vote::compact_scheme_tag(scheme)])
                    .ok_or_else(|| malformed("attendance scheme differs from signing key"))?
            };
            let (domain, chain_id, genesis, height, block_id, validator): (
                String,
                String,
                String,
                u64,
                String,
                String,
            ) = serde_json::from_slice(message).map_err(malformed)?;
            if domain != postfiat_types::BLOCK_ATTENDANCE_MESSAGE_DOMAIN
                || chain_id != self.domain.chain_id
                || genesis != self.domain.genesis_hash
                || height == 0
                || block_id.len() != 96
                || validator != public.node_id
                || postfiat_types::block_attendance_vote_message(
                    &chain_id, &genesis, height, &block_id, &validator,
                ) != message
            {
                return Err(refusal(
                    "validator_signer_domain_refused",
                    "not an attendance vote of this validator on this chain",
                ));
            }
            return Ok(());
        }
        let slot = decode_slot(public, context, message)?;
        if slot.chain_id != self.domain.chain_id || slot.genesis != self.domain.genesis_hash {
            return Err(refusal(
                "validator_signer_domain_refused",
                "request names a chain id or genesis hash this guard does not sign for",
            ));
        }
        let mut state = self.consensus()?;
        if state.min_height.is_some_and(|floor| slot.height < floor) {
            return Err(refusal(
                "validator_signer_stale_round",
                "request is below the initialized round floor",
            ));
        }
        // Committee changes, key aliases and protocol-version changes cannot
        // create a second signing family for the same key, chain and phase.
        let public_bytes = hex_to_bytes(&public.public_key_hex).map_err(malformed)?;
        let family = family_id(&public_bytes, context, &slot, &slot.phase)?;
        let mark = Mark {
            height: slot.height,
            view: slot.view,
            message: hash_hex("postfiat.validator-signer.message.v1", message),
        };
        refuse_cross_phase_regression(&state, &public_bytes, context, &slot, &family)?;
        if let Some(old) = state.families.get(&family) {
            if (mark.height, mark.view) < (old.height, old.view) {
                return Err(refusal(
                    "validator_signer_stale_round",
                    "request is below the durable round floor",
                ));
            }
            if (mark.height, mark.view) == (old.height, old.view) {
                return if mark.message == old.message {
                    Ok(())
                } else {
                    Err(refusal(
                        "validator_signer_double_sign",
                        "different message for the same durable signing slot",
                    ))
                };
            }
        } else if state.families.len() >= MAX_FAMILIES {
            return Err(refusal(
                "validator_signer_state_full",
                "signing family limit reached; no history is discarded",
            ));
        }
        let now = now_ms();
        let allowance = state
            .allowance
            .unwrap_or_else(|| Allowance::full(now))
            .at(now);
        let cost = advance_cost(state.top(), (slot.height, slot.view));
        let left = allowance
            .milli_steps
            .checked_sub(cost.saturating_mul(1_000))
            .ok_or_else(|| {
                refusal(
                    "validator_signer_advance_refused",
                    format!(
                        "height {} view {} is {cost} steps above the highest round signed; \
                         {} are allowed now (the allowance refills {ALLOWANCE_STEPS_PER_SECOND} a second)",
                        slot.height,
                        slot.view,
                        allowance.milli_steps / 1_000
                    ),
                )
            })?;
        let mut next = state.clone();
        next.families.insert(family, mark);
        next.allowance = Some(Allowance {
            milli_steps: left,
            at_ms: allowance.at_ms,
        });
        if let Err(error) = self.persist(&next) {
            self.consensus_poisoned.store(true, AtomicOrdering::SeqCst);
            return Err(refusal("validator_signer_state_unavailable", error));
        }
        *state = next;
        Ok(())
    }
}

/// Steps a request at `round` advances past `top`: the heights it climbs
/// plus its view at the new height, or the views it climbs at the same
/// height. Nothing for a round at or below the top.
fn advance_cost(top: (u64, u64), round: (u64, u64)) -> u64 {
    if round.0 > top.0 {
        (round.0 - top.0).saturating_add(round.1)
    } else if round.0 == top.0 && round.1 > top.1 {
        round.1 - top.1
    } else {
        0
    }
}

fn validate_consensus_export(
    export: &ConsensusSignerExportV1,
    domain: &GuardDomain,
    vote: &[ValidatorPublicKey],
) -> io::Result<()> {
    if export.schema != CONSENSUS_SIGNER_EXPORT_SCHEMA_V1 {
        return Err(malformed("not a consensus signer export"));
    }
    if export.chain_id != domain.chain_id || export.genesis_hash != domain.genesis_hash {
        return Err(refusal(
            "validator_signer_domain_refused",
            "the consensus export belongs to another chain id or genesis hash",
        ));
    }
    if !vote.iter().any(|key| key.node_id == export.validator_id) {
        return Err(refusal(
            "validator_signer_import_empty",
            format!(
                "the consensus export is for `{}`, a validator whose key this signer does not hold",
                export.validator_id
            ),
        ));
    }
    if export
        .marks
        .iter()
        .any(|mark| mark.height == 0 || consensus_families(&mark.family).is_none())
    {
        return Err(malformed(
            "a consensus export mark has no height or an unknown family",
        ));
    }
    Ok(())
}

fn consensus_v2_phase_rank(context: &[u8], phase: &str) -> Option<u8> {
    if context == CONSENSUS_V2_VOTE_CONTEXT {
        match phase {
            "prepare" => Some(0),
            "precommit" => Some(1),
            _ => None,
        }
    } else if context == CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT {
        match phase {
            "prepare" | "precommit" => Some(2),
            _ => None,
        }
    } else {
        None
    }
}

/// The node's `require_consensus_v2_monotone_round` and its one timeout
/// per round (`authorize_consensus_v2_timeout_vote`), kept by the signer:
/// a consensus-v2 prepare, precommit or timeout vote is refused below a
/// round any of the four vote families (prepare and precommit votes,
/// prepare-phase and precommit-phase timeouts) of this key and chain has
/// already signed; within the same round, fresh signing must follow strict
/// forward phase order (`prepare < precommit < timeout`, enforcing atomic
/// view abort after a timeout in either phase), while exact retries of an
/// already-authorized same-round slot remain idempotent; and a second
/// timeout vote for one round is refused whatever its phase. Proposals and
/// the legacy block contexts keep their own family only.
fn refuse_cross_phase_regression(
    state: &State,
    public_bytes: &[u8],
    context: &[u8],
    slot: &Slot,
    family: &str,
) -> io::Result<()> {
    let Some(request_rank) = consensus_v2_phase_rank(context, &slot.phase) else {
        return Ok(());
    };
    let round = (slot.height, slot.view);
    let same_slot_existing = state
        .families
        .get(family)
        .filter(|old| (old.height, old.view) == round);
    for sibling_context in [CONSENSUS_V2_VOTE_CONTEXT, CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT] {
        for phase in ["prepare", "precommit"] {
            let sibling = family_id(public_bytes, sibling_context, slot, phase)?;
            if sibling == family {
                continue;
            }
            let Some(mark) = state.families.get(&sibling) else {
                continue;
            };
            if (mark.height, mark.view) > round {
                return Err(refusal(
                    "validator_signer_stale_round",
                    "request is below a round another consensus-v2 vote phase already signed",
                ));
            }
            if (mark.height, mark.view) == round {
                if context == CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT
                    && sibling_context == CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT
                {
                    return Err(refusal(
                        "validator_signer_double_sign",
                        "a timeout vote for this round was already signed in the other phase",
                    ));
                }
                if let Some(sibling_rank) = consensus_v2_phase_rank(sibling_context, phase) {
                    if sibling_rank > request_rank && same_slot_existing.is_none() {
                        return Err(refusal(
                            "validator_signer_stale_round",
                            "request regresses the consensus-v2 phase for a round another phase already signed",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

/// One family the lowering changed: `(family, old height, old view)`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LoweredMarkV1 {
    pub family: String,
    pub height: u64,
    pub view: u64,
}

/// Key-bound consensus export check for `lower_validator_signer_marks`.
/// Ties `export.validator_id` to the guard's own key set (`state.keys`).
pub struct LowerMarksConsensusExport<'a> {
    pub export: &'a ConsensusSignerExportV1,
    pub key_fingerprints: &'a [String],
    pub vote_keys: &'a [ValidatorPublicKey],
}

/// `validator-signer-lower-marks`: with the signer stopped, lowers every
/// consensus mark above `to_height` to `to_height` (the whole height stays
/// refused), preserves any configured `min_height` floor, refills the
/// allowance, and appends what it changed to `lowered.journal` before writing
/// the state. For a floor a caller pushed out of reach.
///
/// `to_height` must be at least `committed_height + 1`: lowering to
/// `committed_height` would reopen `committed_height + 1`, where this key may
/// already have signed. When `consensus_export` is provided, its key
/// fingerprints must match `state.keys`, `export.validator_id` must match a
/// held vote key of this guard, and `to_height` must be at least
/// `max(export.committed_height + 1, max mark height)`.
pub fn lower_validator_signer_marks(
    directory: &Path,
    committed_height: u64,
    to_height: u64,
    reason: &str,
    consensus_export: Option<LowerMarksConsensusExport<'_>>,
) -> io::Result<Vec<LoweredMarkV1>> {
    if to_height == 0 || reason.trim().is_empty() {
        return Err(refusal(
            "validator_signer_state_invalid",
            "--to-height must be nonzero and --reason given",
        ));
    }
    let min_to_height = committed_height.checked_add(1).ok_or_else(|| {
        refusal(
            "validator_signer_state_invalid",
            "--committed-height must be less than u64::MAX",
        )
    })?;
    if to_height < min_to_height {
        return Err(refusal(
            "validator_signer_state_invalid",
            format!(
                "--to-height ({to_height}) must be at least committed_height + 1 ({min_to_height}); \
                 lowering to committed_height ({committed_height}) reopens height {min_to_height}, \
                 where this key may already have signed"
            ),
        ));
    }
    let next_height = to_height.checked_add(1).ok_or_else(|| {
        refusal(
            "validator_signer_state_invalid",
            "--to-height must be less than u64::MAX",
        )
    })?;
    let directory = checked_directory(directory)?;
    let _lock = take_lock(&directory, false)?;
    let mut state = read_state(&directory)?;
    let old_floor = state.min_height;
    if let Some(floor) = old_floor {
        if next_height < floor {
            return Err(refusal(
                "validator_signer_state_invalid",
                format!(
                    "--to-height ({to_height}) would reopen height {next_height}, \
                     below the configured min_height ({floor})"
                ),
            ));
        }
    }
    let consensus_export_info = if let Some(bound) = consensus_export {
        let mut keys = bound.key_fingerprints.to_vec();
        keys.sort();
        keys.dedup();
        if keys.is_empty() || state.keys != keys {
            return Err(refusal(
                "validator_signer_state_invalid",
                "checksum, key set or state shape differs",
            ));
        }
        validate_consensus_export(bound.export, &state.domain, bound.vote_keys)?;
        let export_floor = bound.export.lower_marks_floor().ok_or_else(|| {
            refusal(
                "validator_signer_state_invalid",
                "consensus export committed_height must be less than u64::MAX",
            )
        })?;
        if to_height < export_floor {
            return Err(refusal(
                "validator_signer_state_invalid",
                format!(
                    "--to-height ({to_height}) is below the consensus export floor ({export_floor})"
                ),
            ));
        }
        Some((export_floor, bound.export.validator_id.as_str()))
    } else {
        None
    };
    let imported = imported_mark();
    let mut lowered = Vec::new();
    for (family, mark) in &mut state.families {
        if mark.height > to_height {
            lowered.push(LoweredMarkV1 {
                family: family.clone(),
                height: mark.height,
                view: mark.view,
            });
            *mark = Mark {
                height: to_height,
                view: u64::MAX,
                message: imported.clone(),
            };
        }
    }
    state.allowance = Some(Allowance::full(now_ms()));
    let mut entry = serde_json::json!({
        "schema": "postfiat-validator-signer-lowered-v1",
        "at_unix_ms": now_ms(),
        "uid": unsafe { libc::getuid() }, // SAFETY: getuid has no preconditions.
        "committed_height": committed_height,
        "to_height": to_height,
        "reason": reason,
        "old_min_height": old_floor,
        "lowered": lowered,
    });
    if let Some((floor, validator_id)) = consensus_export_info {
        entry["consensus_export_floor"] = serde_json::json!(floor);
        entry["consensus_export_validator_id"] = serde_json::json!(validator_id);
    }
    let mut line = serde_json::to_vec(&entry).map_err(malformed)?;
    line.push(b'\n');
    let mut journal = OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(directory.join(LOWERED_JOURNAL))?;
    owned_private(&journal.metadata()?, false)?;
    journal.write_all(&line)?;
    sync_file(&journal, false)?;
    sync_directory(&directory)?;
    write_state(&directory, &state)?;
    Ok(lowered)
}

/// The durable signing family of one key, context, chain and phase.
fn family_id(public_bytes: &[u8], context: &[u8], slot: &Slot, phase: &str) -> io::Result<String> {
    Ok(hash_hex(
        "postfiat.validator-signer.family.v1",
        &serde_json::to_vec(&(public_bytes, context, &slot.chain_id, &slot.genesis, phase))
            .map_err(malformed)?,
    ))
}

struct Slot {
    chain_id: String,
    genesis: String,
    height: u64,
    view: u64,
    phase: String,
}

/// Strict parser for ordering_fast's length-delimited signing encoding. Labels
/// inside a string are data; nested QC round fields cannot overwrite the vote.
struct Fields<'a>(&'a [u8]);
impl Fields<'_> {
    fn prefix(&mut self, label: &str) -> io::Result<()> {
        self.0 = self
            .0
            .strip_prefix(format!("{label}=").as_bytes())
            .ok_or_else(|| malformed(format!("expected {label}")))?;
        Ok(())
    }
    fn number(&mut self, delimiter: u8) -> io::Result<u64> {
        let end = self
            .0
            .iter()
            .position(|b| *b == delimiter)
            .ok_or_else(|| malformed("missing numeric delimiter"))?;
        let raw = &self.0[..end];
        if raw.is_empty()
            || !raw.iter().all(u8::is_ascii_digit)
            || (raw.len() > 1 && raw[0] == b'0')
        {
            return Err(malformed("noncanonical integer"));
        }
        let value = std::str::from_utf8(raw)
            .map_err(malformed)?
            .parse()
            .map_err(malformed)?;
        self.0 = &self.0[end + 1..];
        Ok(value)
    }
    fn num(&mut self, label: &str) -> io::Result<u64> {
        self.prefix(label)?;
        self.number(b'\n')
    }
    fn text(&mut self, label: &str) -> io::Result<String> {
        self.prefix(label)?;
        let length = usize::try_from(self.number(b':')?).map_err(malformed)?;
        let raw = self
            .0
            .get(..length)
            .ok_or_else(|| malformed("truncated string"))?;
        let result = std::str::from_utf8(raw).map_err(malformed)?.to_string();
        self.0 = self
            .0
            .get(length..)
            .and_then(|rest| rest.strip_prefix(b"\n"))
            .ok_or_else(|| malformed("missing string terminator"))?;
        Ok(result)
    }
    fn present(&mut self, label: &str) -> io::Result<bool> {
        match self.num(label)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(malformed("invalid presence flag")),
        }
    }
    fn round(&mut self) -> io::Result<ConsensusV2Round> {
        Ok(ConsensusV2Round {
            height: self.num("round.height")?,
            view: self.num("round.view")?,
        })
    }
    fn phase(&mut self) -> io::Result<ConsensusV2Phase> {
        match self.text("phase")?.as_str() {
            "prepare" => Ok(ConsensusV2Phase::Prepare),
            "precommit" => Ok(ConsensusV2Phase::Precommit),
            _ => Err(malformed("invalid phase")),
        }
    }
    fn optional_root(&mut self, name: &str) -> io::Result<Option<String>> {
        if self.0.starts_with(format!("{name}=").as_bytes()) {
            self.text(name).map(Some)
        } else {
            Ok(None)
        }
    }
    fn block(&mut self) -> io::Result<ConsensusV2BlockRef> {
        Ok(ConsensusV2BlockRef {
            height: self.num("block.height")?,
            block_id: self.text("block.block_id")?,
            parent_block_id: self.text("block.parent_block_id")?,
            payload_hash: self.text("block.payload_hash")?,
            state_root: self.text("block.state_root")?,
            bridge_exit_root: self.optional_root("block.bridge_exit_root")?,
            pftl_uniswap_receipt_root: self.optional_root("block.pftl_uniswap_receipt_root")?,
            external_lane_export_root: self.optional_root("block.external_lane_export_root")?,
            time_and_late_votes_root: self.optional_root("block.time_and_late_votes_root")?,
        })
    }
    fn qc(&mut self) -> io::Result<Option<ConsensusV2QcRef>> {
        if !self.present("qc.present")? {
            return Ok(None);
        }
        Ok(Some(ConsensusV2QcRef {
            certificate_id: self.text("qc.certificate_id")?,
            round: self.round()?,
            phase: self.phase()?,
            block: self.block()?,
        }))
    }
}

fn decode_slot(public: &ValidatorPublicKey, context: &[u8], message: &[u8]) -> io::Result<Slot> {
    if [
        CONSENSUS_V2_PROPOSAL_CONTEXT,
        CONSENSUS_V2_VOTE_CONTEXT,
        CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
    ]
    .contains(&context)
    {
        let mut f = Fields(message);
        let schema = f.text("schema")?;
        let domain = ConsensusV2Domain {
            schema: f.text("domain.schema")?,
            chain_id: f.text("domain.chain_id")?,
            genesis_hash: f.text("domain.genesis_hash")?,
            protocol_version: u32::try_from(f.num("domain.protocol_version")?)
                .map_err(malformed)?,
            committee_epoch: f.num("domain.committee_epoch")?,
            committee_root: f.text("domain.committee_root")?,
        };
        let round = f.round()?;
        let mut slot = Slot {
            chain_id: domain.chain_id.clone(),
            genesis: domain.genesis_hash.clone(),
            height: round.height,
            view: round.view,
            phase: "proposal".into(),
        };
        // Signature fields are absent from the signed encoding. The public key
        // and validator id come from held custody, never from caller metadata.
        let signature = ConsensusV2Signature {
            algorithm_id: public.algorithm_id.clone(),
            signer: public.node_id.clone(),
            public_key_hex: public.public_key_hex.clone(),
            signature_hex: "00".into(),
        };
        let (encoded, validator) = if context == CONSENSUS_V2_PROPOSAL_CONTEXT {
            let block = f.block()?;
            let valid_qc = f.qc()?;
            let timeout_certificate_id = if f.present("timeout_certificate_id.present")? {
                Some(f.text("timeout_certificate_id")?)
            } else {
                None
            };
            let proposer = f.text("proposer")?;
            let value = ConsensusV2Proposal {
                schema,
                domain,
                round,
                block,
                valid_qc,
                timeout_certificate_id,
                proposer: proposer.clone(),
                signature: signature.into(),
            };
            (
                consensus_v2_proposal_signing_bytes(&value).map_err(malformed)?,
                proposer,
            )
        } else {
            let phase = f.phase()?;
            slot.phase = match phase {
                ConsensusV2Phase::Prepare => "prepare",
                ConsensusV2Phase::Precommit => "precommit",
            }
            .into();
            if context == CONSENSUS_V2_VOTE_CONTEXT {
                let block = if f.present("block.present")? {
                    Some(f.block()?)
                } else {
                    None
                };
                let validator = f.text("validator")?;
                let value = ConsensusV2Vote {
                    schema,
                    domain,
                    round,
                    phase,
                    block,
                    validator: validator.clone(),
                    signature,
                };
                (
                    consensus_v2_vote_signing_bytes(&value).map_err(malformed)?,
                    validator,
                )
            } else {
                let high_qc = f.qc()?;
                let validator = f.text("validator")?;
                let value = ConsensusV2TimeoutVote {
                    schema,
                    domain,
                    round,
                    phase,
                    high_qc,
                    validator: validator.clone(),
                    signature,
                };
                (
                    consensus_v2_timeout_vote_signing_bytes(&value).map_err(malformed)?,
                    validator,
                )
            }
        };
        // Re-encoding checks the complete preimage including its scheme suffix.
        if encoded != message || validator != public.node_id {
            return Err(malformed(
                "noncanonical message or signer identity mismatch",
            ));
        }
        return Ok(slot);
    }
    legacy_slot(public, context, message)
}

fn legacy_slot(public: &ValidatorPublicKey, context: &[u8], message: &[u8]) -> io::Result<Slot> {
    let value: serde_json::Value = serde_json::from_slice(message).map_err(malformed)?;
    let a = value
        .as_array()
        .ok_or_else(|| malformed("expected legacy signing tuple"))?;
    let string = |a: &[serde_json::Value], i: usize| {
        a.get(i)
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| malformed("invalid tuple string"))
    };
    let number = |a: &[serde_json::Value], i: usize| {
        a.get(i)
            .and_then(|v| v.as_u64())
            .ok_or_else(|| malformed("invalid tuple integer"))
    };
    let (domain, offset, height_index, signer) = if context == BLOCK_CERTIFICATE_SIGNATURE_CONTEXT {
        match (a.len(), a.first().and_then(|v| v.as_str())) {
            (
                3,
                Some(
                    "postfiat.block_certificate_vote.message.v3"
                    | "postfiat.block_certificate_vote.message.v4"
                    | "postfiat.block_certificate_vote.message.v5"
                    | "postfiat.block_certificate_vote.message.v6",
                ),
            ) => {
                let d = a[1]
                    .as_array()
                    .ok_or_else(|| malformed("invalid vote domain"))?;
                let tail = a[2]
                    .as_array()
                    .ok_or_else(|| malformed("invalid vote tail"))?;
                // v3: 12 domain fields; v4 adds the PFTL-Uniswap receipt root;
                // v5 adds the external-lane export root after both optional roots;
                // v6 adds the block time and late votes root after it.
                let expected = if a[0] == "postfiat.block_certificate_vote.message.v6" {
                    15
                } else if a[0] == "postfiat.block_certificate_vote.message.v5" {
                    14
                } else if a[0] == "postfiat.block_certificate_vote.message.v4" {
                    13
                } else {
                    12
                };
                if d.len() != expected || tail.len() != 4 || !tail[3].is_boolean() {
                    return Err(malformed("invalid vote tuple shape"));
                }
                (d.as_slice(), 0, 4, string(tail, 2)?)
            }
            (16, Some("postfiat.block_certificate_vote.message.v2")) => {
                (a.as_slice(), 1, 5, string(a, 14)?)
            }
            (13, _) => (a.as_slice(), 0, 3, string(a, 11)?),
            (14, _) => (a.as_slice(), 0, 4, string(a, 12)?),
            _ => return Err(malformed("unsupported block vote tuple")),
        }
    } else if context == BLOCK_TIMEOUT_SIGNATURE_CONTEXT {
        match a.len() {
            7 => (a.as_slice(), 0, 3, string(a, 6)?),
            8 => (a.as_slice(), 0, 4, string(a, 7)?),
            _ => return Err(malformed("unsupported timeout tuple")),
        }
    } else if context == BLOCK_PROPOSAL_SIGNATURE_CONTEXT {
        match (a.len(), a.first().and_then(|v| v.as_str())) {
            (14, Some("postfiat.block_proposal.signature-message.v2"))
            | (15, Some("postfiat.block_proposal.signature-message.v3"))
            | (16, Some("postfiat.block_proposal.signature-message.v4"))
            // v5 nests (bridge-exit, PFTL-Uniswap, export) roots in one element.
            | (15, Some("postfiat.block_proposal.signature-message.v5"))
            // v6 nests four roots: the three of v5 and the time and late votes root.
            | (15, Some("postfiat.block_proposal.signature-message.v6")) => {
                (a.as_slice(), 1, 4, string(a, 7)?)
            }
            (12, _) => (a.as_slice(), 0, 3, string(a, 6)?),
            _ => return Err(malformed("unsupported proposal tuple")),
        }
    } else {
        return Err(malformed("unsupported signing context"));
    };
    let chain_id = string(domain, offset)?;
    let genesis = string(domain, offset + 1)?;
    let protocol = number(domain, offset + 2)?;
    let height = number(domain, height_index)?;
    let view = number(domain, height_index + 1)?;
    if signer != public.node_id
        || !valid_domain(&chain_id, &genesis)
        || protocol == 0
        || protocol > u32::MAX as u64
        || height == 0
    {
        return Err(malformed("invalid chain, height or validator identity"));
    }
    Ok(Slot {
        chain_id,
        genesis,
        height,
        view,
        phase: "legacy".into(),
    })
}

#[cfg(test)]
mod tests;
