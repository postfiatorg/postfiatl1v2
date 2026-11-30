//! Block clock and late votes (decision 4 of 30 November 2026).
//!
//! From `Genesis::block_clock_activation_height` on, every block carries a
//! time and the signed votes for recent blocks that arrived after those
//! blocks' certificates closed. The rules, the proposer's choice of both, the
//! pool a validator keeps of late votes it has heard of, and the attendance
//! read live here. Hashing and signing of the new fields are in
//! `consensus_artifacts.rs` (the `v6` encodings) and `consensus_v2_finality.rs`.
//!
//! How a late vote reaches the next proposer: the validator that runs a block
//! round keeps listening for vote replies after the certificate closes (as it
//! already did for the vote record). Each late reply holds that validator's
//! signed vote for the block. The round runner keeps it in its own pool and
//! relays it to every validator in the topology (`late_vote_relay` transport
//! message). Every validator keeps the votes it is sent in its pool. Whoever
//! proposes one of the next `LATE_VOTE_WINDOW_BLOCKS` blocks, at any view,
//! includes the votes in its pool that are still valid.

use super::*;
use postfiat_types::{
    block_clock_active_at, block_time_and_late_votes_root, LateBlockVote,
    BLOCK_TIME_MAX_FUTURE_DRIFT_MS, LATE_VOTE_WINDOW_BLOCKS, MAX_LATE_VOTES_PER_BLOCK,
};

pub const LATE_VOTE_POOL_DIR: &str = "late-vote-pool";
pub const BLOCK_CLOCK_FIELDS_DIR: &str = "block-clock-fields";
/// Pool entries further below the tip than this are deleted.
const POOL_KEEP_BLOCKS: u64 = LATE_VOTE_WINDOW_BLOCKS * 4;
/// Most pool entries one relay message may carry.
pub const MAX_LATE_VOTES_PER_RELAY: usize = 64;
/// Most heights one attendance read may cover.
pub const MAX_ATTENDANCE_HEIGHTS: u64 = 2_000;
const MAX_LATE_VOTE_FILE_BYTES: u64 = 64 * 1024;

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub fn unix_now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// The fields are present exactly from the activation height on.
pub(crate) fn validate_block_clock_presence(
    genesis: &Genesis,
    height: u64,
    block_time_ms: Option<u64>,
    late_votes: &[LateBlockVote],
) -> io::Result<()> {
    match (block_clock_active_at(genesis, height), block_time_ms) {
        (false, None) if late_votes.is_empty() => Ok(()),
        (false, _) => Err(invalid(format!(
            "block {height} carries a block time or late votes before the block clock activation height"
        ))),
        (true, None) => Err(invalid(format!(
            "block {height} omits its block time after the block clock activation height"
        ))),
        (true, Some(0)) => Err(invalid(format!("block {height} has block time zero"))),
        (true, Some(_)) if late_votes.len() > MAX_LATE_VOTES_PER_BLOCK => Err(invalid(format!(
            "block {height} carries {} late votes, more than {MAX_LATE_VOTES_PER_BLOCK}",
            late_votes.len()
        ))),
        (true, Some(_)) => Ok(()),
    }
}

/// True when `validator`'s vote for `block` is already in the block's own
/// certificate: the legacy certificate or either consensus v2 QC.
pub fn counted_in_certificate(block: &BlockRecord, validator: &str) -> bool {
    block
        .header
        .certificate
        .votes
        .iter()
        .any(|vote| vote.validator == validator)
        || block
            .header
            .consensus_v2_commit
            .as_ref()
            .is_some_and(|commit| {
                commit
                    .prepare_qc
                    .votes
                    .iter()
                    .chain(commit.precommit_qc.votes.iter())
                    .any(|vote| vote.validator == validator)
            })
}

fn recent_block(recent: &[BlockRecord], height: u64) -> Option<&BlockRecord> {
    recent.iter().find(|block| block.header.height == height)
}

/// One late vote on its own: inside the window of the block at `height`, from
/// a member of the voted block's validator set, not already counted, not
/// already carried by a block between, and a valid signature over exactly the
/// voted block. Returns the voter's position in that set (for ordering).
fn check_one_late_vote(
    genesis: &Genesis,
    registry: &ValidatorRegistry,
    height: u64,
    recent: &[BlockRecord],
    late_vote: &LateBlockVote,
) -> io::Result<usize> {
    let voted_height = late_vote.block_height;
    let validator = late_vote.vote.validator.as_str();
    if voted_height == 0
        || voted_height >= height
        || height - voted_height > LATE_VOTE_WINDOW_BLOCKS
    {
        return Err(invalid(format!(
            "late vote from `{validator}` for block {voted_height} is outside the {LATE_VOTE_WINDOW_BLOCKS}-block window of block {height}"
        )));
    }
    let block = recent_block(recent, voted_height).ok_or_else(|| {
        invalid(format!(
            "late vote from `{validator}` names block {voted_height}, which this validator does not hold"
        ))
    })?;
    let validators = &block.header.certificate.validators;
    let index = validators
        .iter()
        .position(|member| member == validator)
        .ok_or_else(|| {
            invalid(format!(
                "late vote from `{validator}`, who is not in the validator set of block {voted_height}"
            ))
        })?;
    if counted_in_certificate(block, validator) {
        return Err(invalid(format!(
            "late vote from `{validator}` for block {voted_height} is already in that block's certificate"
        )));
    }
    for carrier in recent
        .iter()
        .filter(|carrier| carrier.header.height > voted_height && carrier.header.height < height)
    {
        if carrier.header.late_votes.iter().any(|carried| {
            carried.block_height == voted_height && carried.vote.validator == validator
        }) {
            return Err(invalid(format!(
                "late vote from `{validator}` for block {voted_height} is already carried by block {}",
                carrier.header.height
            )));
        }
    }
    let context = format!("block {voted_height} late vote");
    let registry_root = certificate_registry_root_or_legacy(
        &block.header.certificate.registry_root,
        registry,
        validators,
        &context,
    )?;
    verify_block_certificate_vote(
        genesis,
        block,
        registry,
        &late_vote.vote,
        validator,
        &registry_root,
    )
    .map_err(|error| {
        invalid(format!(
            "late vote from `{validator}` for block {voted_height} does not verify: {error}"
        ))
    })?;
    Ok(index)
}

/// Every rule a block's time and late votes must meet. `recent` holds the
/// ancestors of the block at `height`, in height order, at least the
/// `LATE_VOTE_WINDOW_BLOCKS` before it (fewer near genesis). `voter_now_ms`
/// is the checking validator's own clock when it is about to vote; a block
/// that is applied or replayed is checked without it.
pub(crate) fn validate_block_clock_rules(
    genesis: &Genesis,
    registry: &ValidatorRegistry,
    height: u64,
    recent: &[BlockRecord],
    block_time_ms: Option<u64>,
    late_votes: &[LateBlockVote],
    voter_now_ms: Option<u64>,
) -> io::Result<()> {
    validate_block_clock_presence(genesis, height, block_time_ms, late_votes)?;
    let Some(block_time_ms) = block_time_ms else {
        return Ok(());
    };
    if let Some(parent_time) = height
        .checked_sub(1)
        .and_then(|parent| recent_block(recent, parent))
        .and_then(|parent| parent.header.block_time_ms)
    {
        if block_time_ms <= parent_time {
            return Err(invalid(format!(
                "block {height} time {block_time_ms} ms is not after its parent's time {parent_time} ms"
            )));
        }
    }
    if let Some(now) = voter_now_ms {
        if block_time_ms > now.saturating_add(BLOCK_TIME_MAX_FUTURE_DRIFT_MS) {
            return Err(invalid(format!(
                "block {height} time {block_time_ms} ms is more than {BLOCK_TIME_MAX_FUTURE_DRIFT_MS} ms ahead of this validator's clock {now} ms"
            )));
        }
    }
    let mut last: Option<(u64, usize)> = None;
    for late_vote in late_votes {
        let index = check_one_late_vote(genesis, registry, height, recent, late_vote)?;
        let key = (late_vote.block_height, index);
        if last.is_some_and(|last| key <= last) {
            return Err(invalid(format!(
                "block {height} late votes are duplicated or not in height and validator order"
            )));
        }
        last = Some(key);
    }
    Ok(())
}

/// The ancestors a block at `height` is checked against: the parent, and back
/// to the oldest height `voted_heights` names (bounded by the window). A block
/// without late votes reads its parent only.
pub(crate) fn recent_blocks_for(
    store: &NodeStore,
    height: u64,
    voted_heights: impl IntoIterator<Item = u64>,
) -> io::Result<Vec<BlockRecord>> {
    if height <= 1 {
        return Ok(Vec::new());
    }
    let oldest_allowed = height.saturating_sub(LATE_VOTE_WINDOW_BLOCKS).max(1);
    let first = voted_heights
        .into_iter()
        .filter(|voted| *voted >= oldest_allowed && *voted < height)
        .min()
        .unwrap_or(height - 1)
        .min(height - 1);
    let count = usize::try_from(height - first).map_err(invalid_data)?;
    store.read_blocks_window(Some(first), count)
}

fn current_registry(store: &NodeStore) -> io::Result<ValidatorRegistry> {
    read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))
}

/// The check a voter runs on a proposal before it signs anything for it.
pub(crate) fn validate_proposal_block_clock(
    store: &NodeStore,
    genesis: &Genesis,
    proposal: &BlockProposalFile,
    voter_now_ms: Option<u64>,
) -> io::Result<()> {
    validate_block_clock_presence(
        genesis,
        proposal.block_height,
        proposal.block_time_ms,
        &proposal.late_votes,
    )?;
    if proposal.block_time_ms.is_none() {
        return Ok(());
    }
    let recent = recent_blocks_for(
        store,
        proposal.block_height,
        proposal
            .late_votes
            .iter()
            .map(|late_vote| late_vote.block_height),
    )?;
    if let Some(parent) = recent.last() {
        if parent.header.block_hash != proposal.parent_hash {
            return Err(invalid(format!(
                "block {} parent is not this validator's tip",
                proposal.block_height
            )));
        }
    }
    validate_block_clock_rules(
        genesis,
        &current_registry(store)?,
        proposal.block_height,
        &recent,
        proposal.block_time_ms,
        &proposal.late_votes,
        voter_now_ms,
    )?;
    remember_block_clock_fields(store.data_dir(), proposal)
}

/// `validate_proposal_block_clock` for a data directory, with this machine's
/// clock: what a voter checks before it votes.
pub fn check_proposal_block_clock(data_dir: &Path, proposal: &BlockProposalFile) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    validate_proposal_block_clock(
        &store,
        &store.read_genesis()?,
        proposal,
        Some(unix_now_ms()),
    )
}

/// The check a validator runs on a certified block before it applies it. The
/// quorum already signed the time and the late votes; this refuses a block
/// that breaks a rule even so.
pub(crate) fn validate_certified_block_clock(
    data_dir: &Path,
    genesis: &Genesis,
    height: u64,
    certificate: Option<&BlockCertificateFile>,
) -> io::Result<()> {
    let Some(certificate) = certificate else {
        return Ok(());
    };
    validate_block_clock_presence(
        genesis,
        height,
        certificate.block_time_ms,
        &certificate.late_votes,
    )?;
    if certificate.block_time_ms.is_none() {
        return Ok(());
    }
    let store = NodeStore::new(data_dir);
    let recent = recent_blocks_for(
        &store,
        height,
        certificate
            .late_votes
            .iter()
            .map(|late_vote| late_vote.block_height),
    )?;
    validate_block_clock_rules(
        genesis,
        &current_registry(&store)?,
        height,
        &recent,
        certificate.block_time_ms,
        &certificate.late_votes,
        None,
    )
}

/// The check `verify-blocks` runs on every stored block. A late vote for a
/// block below the history checkpoint cannot be checked again (that block is
/// gone); it was checked when the block was first applied.
pub(crate) fn validate_replayed_block_clock(
    genesis: &Genesis,
    registry: &ValidatorRegistry,
    block: &BlockRecord,
    recent: &[BlockRecord],
    history_base_height: u64,
) -> io::Result<()> {
    let late_votes = block
        .header
        .late_votes
        .iter()
        .filter(|late_vote| late_vote.block_height > history_base_height)
        .cloned()
        .collect::<Vec<_>>();
    if late_votes.len() != block.header.late_votes.len() {
        validate_block_clock_presence(
            genesis,
            block.header.height,
            block.header.block_time_ms,
            &block.header.late_votes,
        )?;
    }
    validate_block_clock_rules(
        genesis,
        registry,
        block.header.height,
        recent,
        block.header.block_time_ms,
        &late_votes,
        None,
    )
}

// --------------------------------------------------------------------------
// The proposer's choice.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct BlockClockFields {
    block_height: u64,
    block_time_ms: u64,
    late_votes: Vec<LateBlockVote>,
}

fn block_clock_fields_path(data_dir: &Path, height: u64, root: &str) -> PathBuf {
    data_dir
        .join(BLOCK_CLOCK_FIELDS_DIR)
        .join(format!("h{height:020}-{root}.json"))
}

/// Keeps the time and late votes of a proposal this validator proposed or
/// checked, under its root. A proposer at a later view whose timeout
/// certificate fixes this block (by its root) must propose it again with the
/// very same fields, and reads them here.
fn remember_block_clock_fields(data_dir: &Path, proposal: &BlockProposalFile) -> io::Result<()> {
    let Some(block_time_ms) = proposal.block_time_ms else {
        return Ok(());
    };
    let root = block_time_and_late_votes_root(block_time_ms, &proposal.late_votes);
    let path = block_clock_fields_path(data_dir, proposal.block_height, &root);
    if !path.exists() {
        let fields = BlockClockFields {
            block_height: proposal.block_height,
            block_time_ms,
            late_votes: proposal.late_votes.clone(),
        };
        std::fs::create_dir_all(data_dir.join(BLOCK_CLOCK_FIELDS_DIR))?;
        atomic_write(&path, serde_json::to_vec(&fields).map_err(invalid_data)?)?;
    }
    prune_height_files(
        &data_dir.join(BLOCK_CLOCK_FIELDS_DIR),
        proposal.block_height.saturating_sub(POOL_KEEP_BLOCKS),
    );
    Ok(())
}

fn remembered_block_clock_fields(
    data_dir: &Path,
    height: u64,
    root: &str,
) -> io::Result<Option<BlockClockFields>> {
    let path = block_clock_fields_path(data_dir, height, root);
    if !path.exists() {
        return Ok(None);
    }
    let fields: BlockClockFields = read_json_file(&path, "block clock fields")?;
    if fields.block_height != height
        || block_time_and_late_votes_root(fields.block_time_ms, &fields.late_votes) != root
    {
        return Err(invalid(format!(
            "remembered block clock fields `{}` do not match their name",
            path.display()
        )));
    }
    Ok(Some(fields))
}

/// Deletes `h<height>-…` files below `below_height`; failures are ignored
/// (an old file costs disk only).
fn prune_height_files(dir: &Path, below_height: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(height) = name
            .to_str()
            .and_then(|name| name.strip_prefix('h'))
            .and_then(|rest| rest.get(..20))
            .and_then(|digits| digits.parse::<u64>().ok())
        else {
            continue;
        };
        if height < below_height {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// Sets the proposal's time and late votes from the activation height on:
/// the time is this validator's clock, raised to one millisecond after the
/// parent's time when the clock is behind it; the late votes are every vote
/// in the pool that passes the rules, oldest height first. A proposal at a
/// later view whose timeout certificate fixes the block re-uses that block's
/// fields.
pub(crate) fn stamp_block_proposal(
    store: &NodeStore,
    genesis: &Genesis,
    proposal: &mut BlockProposalFile,
    timeout_certificate_file: Option<&Path>,
) -> io::Result<()> {
    if !block_clock_active_at(genesis, proposal.block_height) {
        return Ok(());
    }
    if let Some(path) = timeout_certificate_file {
        let certificate = read_block_timeout_certificate_file(path)?;
        if let Some(block) = certificate
            .consensus_v2_certificate
            .as_ref()
            .and_then(|certificate| certificate.high_qc.as_ref())
            .map(|qc| &qc.block)
            .filter(|block| block.height == proposal.block_height)
        {
            if let Some(root) = block.time_and_late_votes_root.as_deref() {
                let fields = remembered_block_clock_fields(
                    store.data_dir(),
                    proposal.block_height,
                    root,
                )?
                .ok_or_else(|| {
                    invalid(format!(
                        "the timeout certificate fixes block {} with block time and late votes root {root}, which this validator never saw",
                        proposal.block_height
                    ))
                })?;
                proposal.block_time_ms = Some(fields.block_time_ms);
                proposal.late_votes = fields.late_votes;
                return Ok(());
            }
        }
    }
    let pool = read_late_vote_pool(store.data_dir())?;
    let recent = recent_blocks_for(
        store,
        proposal.block_height,
        pool.iter().map(|late_vote| late_vote.block_height),
    )?;
    let parent_time = recent
        .last()
        .filter(|parent| parent.header.height + 1 == proposal.block_height)
        .and_then(|parent| parent.header.block_time_ms);
    let now = unix_now_ms();
    let block_time_ms = match parent_time {
        Some(parent_time) if now <= parent_time => parent_time.saturating_add(1),
        _ => now,
    };
    let registry = current_registry(store)?;
    let mut chosen = Vec::new();
    for late_vote in pool {
        if let Ok(index) = check_one_late_vote(
            genesis,
            &registry,
            proposal.block_height,
            &recent,
            &late_vote,
        ) {
            chosen.push(((late_vote.block_height, index), late_vote));
        }
    }
    chosen.sort_by_key(|(key, _)| *key);
    chosen.dedup_by(|right, left| right.0 == left.0);
    chosen.truncate(MAX_LATE_VOTES_PER_BLOCK);
    proposal.block_time_ms = Some(block_time_ms);
    proposal.late_votes = chosen.into_iter().map(|(_, late_vote)| late_vote).collect();
    remember_block_clock_fields(store.data_dir(), proposal)?;
    prune_height_files(
        &store.data_dir().join(LATE_VOTE_POOL_DIR),
        proposal.block_height.saturating_sub(POOL_KEEP_BLOCKS),
    );
    Ok(())
}

// --------------------------------------------------------------------------
// The late vote pool.

fn is_pool_name_part(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_' || byte == b'.'
        })
        && value != "."
        && value != ".."
}

/// Admits signed late votes into this validator's pool after cheap checks
/// (shape, size, a plausible height). The full check, signature included,
/// runs when a proposer picks them and when every voter checks the proposal,
/// so a bad vote here costs only disk. Returns how many were new.
pub fn admit_late_votes_to_pool(
    data_dir: &Path,
    late_votes: &[LateBlockVote],
) -> io::Result<usize> {
    if late_votes.len() > MAX_LATE_VOTES_PER_RELAY {
        return Err(invalid(format!(
            "at most {MAX_LATE_VOTES_PER_RELAY} late votes are admitted at once"
        )));
    }
    let store = NodeStore::new(data_dir);
    let tip = store.read_chain_tip().map(|tip| tip.height).unwrap_or(0);
    // Only votes of the current validators are kept, so the pool holds at
    // most one file per validator for each height it keeps.
    let members = store
        .read_governance()
        .and_then(|governance| active_validator_ids(&governance))
        .unwrap_or_default();
    let dir = data_dir.join(LATE_VOTE_POOL_DIR);
    std::fs::create_dir_all(&dir)?;
    prune_height_files(&dir, tip.saturating_sub(POOL_KEEP_BLOCKS));
    let mut admitted = 0;
    for late_vote in late_votes {
        let vote = &late_vote.vote;
        if late_vote.block_height == 0
            || late_vote.block_height.saturating_add(POOL_KEEP_BLOCKS) < tip
            || late_vote.block_height > tip.saturating_add(LATE_VOTE_WINDOW_BLOCKS)
            || !vote.accept
            || !members.iter().any(|member| member == &vote.validator)
            || !is_pool_name_part(&vote.validator)
            || vote.vote_id.len() > 256
            || vote.signature_hex.len() > 16 * 1024
            || vote.public_key_hex.len() > 8 * 1024
            || vote.registry_root.len() > 256
            || vote.algorithm_id.len() > 64
        {
            continue;
        }
        let path = dir.join(format!(
            "h{:020}-{}.json",
            late_vote.block_height, vote.validator
        ));
        if path.exists() {
            continue;
        }
        atomic_write(&path, serde_json::to_vec(late_vote).map_err(invalid_data)?)?;
        admitted += 1;
    }
    Ok(admitted)
}

/// Every vote in the pool; unreadable entries are skipped.
pub fn read_late_vote_pool(data_dir: &Path) -> io::Result<Vec<LateBlockVote>> {
    let dir = data_dir.join(LATE_VOTE_POOL_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut votes = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        if entry
            .metadata()
            .map(|metadata| metadata.len() > MAX_LATE_VOTE_FILE_BYTES)
            .unwrap_or(true)
        {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(late_vote) = serde_json::from_slice::<LateBlockVote>(&bytes) {
                votes.push(late_vote);
            }
        }
    }
    votes.sort_by(|left, right| {
        (left.block_height, &left.vote.validator).cmp(&(right.block_height, &right.vote.validator))
    });
    Ok(votes)
}

// --------------------------------------------------------------------------
// The attendance read: from blocks alone.

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LateAttendance {
    pub validator: String,
    /// The block that carries the vote.
    pub carried_in_height: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeightAttendance {
    pub height: u64,
    pub block_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_time_ms: Option<u64>,
    pub proposer: String,
    pub in_certificate: Vec<String>,
    pub late_on_chain: Vec<LateAttendance>,
    pub absent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorAttendance {
    pub validator: String,
    /// Blocks in the range whose validator set holds this validator.
    pub member_blocks: u64,
    pub in_certificate: u64,
    pub late_on_chain: u64,
    pub absent: u64,
    /// (in certificate + late on chain) / member blocks, in basis points.
    pub present_bps: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockAttendanceReport {
    pub schema: String,
    pub chain_id: String,
    pub from_height: u64,
    pub to_height: u64,
    pub tip_height: u64,
    pub late_vote_window_blocks: u64,
    /// Heights up to this one can no longer gain a late vote. Above it a
    /// validator shown absent may still be carried by a later block.
    pub final_through_height: u64,
    pub validators: Vec<ValidatorAttendance>,
    pub heights: Vec<HeightAttendance>,
}

pub const BLOCK_ATTENDANCE_SCHEMA: &str = "postfiat.block_attendance.v1";

/// Per height and validator: in the block's certificate, carried later as a
/// late vote, or absent. Reads blocks only, so a follower or read server that
/// holds the blocks gives the same answer as a validator.
pub fn block_attendance(
    data_dir: &Path,
    from_height: u64,
    to_height: Option<u64>,
) -> io::Result<BlockAttendanceReport> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let tip_height = store.read_chain_tip()?.height;
    if from_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "attendance from_height must be at least 1",
        ));
    }
    let to_height = to_height.unwrap_or(tip_height).min(tip_height);
    if to_height < from_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("attendance range {from_height}..={to_height} is empty (tip {tip_height})"),
        ));
    }
    if to_height - from_height + 1 > MAX_ATTENDANCE_HEIGHTS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("attendance range is limited to {MAX_ATTENDANCE_HEIGHTS} heights"),
        ));
    }
    let last_read = to_height
        .saturating_add(LATE_VOTE_WINDOW_BLOCKS)
        .min(tip_height);
    let count = usize::try_from(last_read - from_height + 1).map_err(invalid_data)?;
    let blocks = store.read_blocks_window(Some(from_height), count)?;
    let mut late: BTreeMap<(u64, String), u64> = BTreeMap::new();
    for carrier in &blocks {
        for late_vote in &carrier.header.late_votes {
            late.entry((late_vote.block_height, late_vote.vote.validator.clone()))
                .or_insert(carrier.header.height);
        }
    }
    let mut summary: BTreeMap<String, ValidatorAttendance> = BTreeMap::new();
    let mut heights = Vec::new();
    for block in blocks
        .iter()
        .filter(|block| block.header.height <= to_height)
    {
        let height = block.header.height;
        let mut row = HeightAttendance {
            height,
            block_hash: block.header.block_hash.clone(),
            block_time_ms: block.header.block_time_ms,
            proposer: block.header.proposer.clone(),
            in_certificate: Vec::new(),
            late_on_chain: Vec::new(),
            absent: Vec::new(),
        };
        for validator in &block.header.certificate.validators {
            let entry = summary
                .entry(validator.clone())
                .or_insert_with(|| ValidatorAttendance {
                    validator: validator.clone(),
                    member_blocks: 0,
                    in_certificate: 0,
                    late_on_chain: 0,
                    absent: 0,
                    present_bps: 0,
                });
            entry.member_blocks += 1;
            if counted_in_certificate(block, validator) {
                entry.in_certificate += 1;
                row.in_certificate.push(validator.clone());
            } else if let Some(carrier) = late.get(&(height, validator.clone())) {
                entry.late_on_chain += 1;
                row.late_on_chain.push(LateAttendance {
                    validator: validator.clone(),
                    carried_in_height: *carrier,
                });
            } else {
                entry.absent += 1;
                row.absent.push(validator.clone());
            }
        }
        heights.push(row);
    }
    let validators = summary
        .into_values()
        .map(|mut entry| {
            entry.present_bps = (entry.in_certificate + entry.late_on_chain)
                .saturating_mul(10_000)
                .checked_div(entry.member_blocks)
                .unwrap_or(0);
            entry
        })
        .collect();
    Ok(BlockAttendanceReport {
        schema: BLOCK_ATTENDANCE_SCHEMA.to_string(),
        chain_id: genesis.chain_id,
        from_height,
        to_height,
        tip_height,
        late_vote_window_blocks: LATE_VOTE_WINDOW_BLOCKS,
        final_through_height: tip_height.saturating_sub(LATE_VOTE_WINDOW_BLOCKS),
        validators,
        heights,
    })
}

#[cfg(test)]
#[path = "block_clock_tests.rs"]
mod tests;
