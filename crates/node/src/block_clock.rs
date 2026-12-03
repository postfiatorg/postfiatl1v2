//! Block clock and late votes (decision 4 of 30 November 2026).
//!
//! From `Genesis::block_clock_activation_height` on (a consensus v2 chain
//! only), every block carries a time and attendance votes for earlier blocks
//! whose certificate closed without the voter. This module holds the rules,
//! the proposer's choice of both, the pool of attendance votes a validator has
//! been sent, and the attendance read. Hashing and signing of the new fields
//! are in `consensus_artifacts.rs` (the `v6` encodings) and
//! `consensus_v2_finality.rs`.
//!
//! What every node checks depends only on data every node holds the same: the
//! carrying block, the block ids and times of earlier blocks (both inside the
//! consensus v2 block id), and the committee in force at the voted block,
//! derived from the governance record of registry updates (`committee_at`).
//! Nothing reads a node's own copy of a certificate, view or proposer: those
//! can differ between nodes for the same committed block. A late vote that
//! duplicates a certificate vote is therefore valid; the attendance read
//! counts the validator once.
//!
//! How a late vote reaches a proposer: when a validator votes prepare for a
//! block it notes the block id. After every block it applies, pushed or
//! pulled in catch-up, it signs an attendance vote for each noted block whose
//! certificates lack its vote, not yet carried and still admissible, and sends
//! it itself to every validator (`late_vote_relay`), again after later applies
//! until a block carries it. Each receiver checks the signature before it
//! keeps the vote; a vote for a block just above the receiver's tip waits in a
//! small buffer until the block arrives. Any proposer whose block still falls
//! in the window carries it. A leader that withholds it cannot stop the others.

use super::*;
use postfiat_types::{
    block_attendance_vote_message, block_clock_active_at, block_time_and_late_votes_root,
    late_vote_window_ms, max_late_votes_per_block, LateBlockVote,
    BLOCK_ATTENDANCE_SIGNATURE_CONTEXT, BLOCK_TIME_MAX_FUTURE_DRIFT_MS, LATE_VOTE_MAX_SPAN_BLOCKS,
};

pub const LATE_VOTE_POOL_DIR: &str = "late-vote-pool";
/// Attendance votes for blocks this node does not hold yet.
pub const LATE_VOTE_EARLY_DIR: &str = "late-vote-early";
/// A vote for a block at most this far above the tip waits for the block.
pub const EARLY_LATE_VOTE_AHEAD_BLOCKS: u64 = 2;
/// Most votes kept for blocks this node does not hold yet (or two per active
/// validator, when that is more).
pub const MAX_EARLY_LATE_VOTES: usize = 64;
/// A pending own attendance vote is sent again at most this often.
const ATTENDANCE_RESEND_INTERVAL_MS: u64 = 2_000;
pub const ATTENDANCE_VOTED_DIR: &str = "attendance-voted";
pub const BLOCK_CLOCK_FIELDS_DIR: &str = "block-clock-fields";
/// Pool and cache entries further below the tip than this are deleted.
const POOL_KEEP_BLOCKS: u64 = LATE_VOTE_MAX_SPAN_BLOCKS * 2;
/// Most votes one relay message may carry.
pub const MAX_LATE_VOTES_PER_RELAY: usize = 64;
/// Most relay budget one sender may spend at this validator per minute: one
/// per relay message plus one per vote not already held here.
const MAX_RELAYED_VOTES_PER_SENDER_PER_MINUTE: u32 = 600;
/// Most pool entries a proposer examines for one block.
const MAX_POOL_CANDIDATES: usize = 4_096;
/// Most heights one attendance read may cover.
pub const MAX_ATTENDANCE_HEIGHTS: u64 = 2_000;
/// `status` warns when the tip's time is this far ahead of this machine's
/// clock: at `BLOCK_TIME_MAX_FUTURE_DRIFT_MS` the validator refuses blocks.
pub const CLOCK_BEHIND_WARNING_MS: u64 = 5_000;
const MAX_POOL_FILE_BYTES: u64 = 64 * 1024;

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
        (true, Some(_)) => Ok(()),
    }
}

/// True when `validator`'s vote is in this copy of the block's certificates.
/// Only the attendance read uses it: two nodes may hold different
/// certificates for the same committed block (a view change), so no rule may.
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

// --------------------------------------------------------------------------
// The committee in force at a height (decision D5).

/// The validators of the block at one height and their keys then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Committee {
    pub(crate) validators: Vec<String>,
    keys: BTreeMap<String, (String, String)>,
}

impl Committee {
    fn position(&self, validator: &str) -> Option<usize> {
        self.validators
            .binary_search_by(|member| member.as_str().cmp(validator))
            .ok()
            .or_else(|| {
                self.validators
                    .iter()
                    .position(|member| member == validator)
            })
    }

    fn key(&self, validator: &str) -> Option<&(String, String)> {
        self.keys.get(validator)
    }
}

/// The committee in force at `height`: today's registry and validators with
/// every registry update not yet in force at `height` undone. An update
/// applies to blocks above its `activation_height`, and records the
/// validators and the subject's key before it, so the state at `height` is
/// read from the first such update; validators no update touches keep
/// today's key. A rotation or removal after a block therefore changes nothing
/// about who could vote for that block, and with which key.
pub(crate) fn committee_at(
    governance: &GovernanceState,
    registry: &ValidatorRegistry,
    height: u64,
) -> io::Result<Committee> {
    let mut later = governance
        .validator_registry_updates
        .iter()
        .enumerate()
        .filter(|(_, update)| update.activation_height >= height)
        .collect::<Vec<_>>();
    later.sort_by_key(|(index, update)| (update.activation_height, *index));
    let validators = match later.first() {
        Some((_, update)) => validator_registry_update_previous_validators(update),
        None => active_validator_ids(governance)?,
    };
    let mut keys = BTreeMap::new();
    for validator in &validators {
        let earlier_record = later
            .iter()
            .find(|(_, update)| &update.subject_node_id == validator)
            .map(|(_, update)| update.previous_record.clone());
        let key = match earlier_record {
            Some(Some(record)) => Some((record.algorithm_id, record.public_key_hex)),
            Some(None) => None,
            None => registry
                .validators
                .iter()
                .find(|record| &record.node_id == validator)
                .map(|record| (record.algorithm_id.clone(), record.public_key_hex.clone())),
        };
        if let Some(key) = key {
            keys.insert(validator.clone(), key);
        }
    }
    Ok(Committee { validators, keys })
}

/// Committees by height, read once per check. A live node derives them
/// from governance and its registry; `verify-blocks` records the committee it
/// replayed each block with (`replayed`).
pub(crate) struct Committees<'a> {
    source: Option<(&'a GovernanceState, &'a ValidatorRegistry)>,
    cache: BTreeMap<u64, Committee>,
}

impl<'a> Committees<'a> {
    pub(crate) fn new(governance: &'a GovernanceState, registry: &'a ValidatorRegistry) -> Self {
        Self {
            source: Some((governance, registry)),
            cache: BTreeMap::new(),
        }
    }

    /// Committees recorded during a replay, one per replayed block.
    pub(crate) fn replayed() -> Self {
        Self {
            source: None,
            cache: BTreeMap::new(),
        }
    }

    /// Records the committee a replay verified the block at `height` with;
    /// keeps only those a later block can still name.
    pub(crate) fn record(
        &mut self,
        height: u64,
        validators: &[String],
        registry: &ValidatorRegistry,
    ) {
        let keys = validators
            .iter()
            .filter_map(|validator| {
                registry
                    .validators
                    .iter()
                    .find(|record| &record.node_id == validator)
                    .map(|record| {
                        (
                            validator.clone(),
                            (record.algorithm_id.clone(), record.public_key_hex.clone()),
                        )
                    })
            })
            .collect();
        self.cache.insert(
            height,
            Committee {
                validators: validators.to_vec(),
                keys,
            },
        );
        let oldest = height.saturating_sub(LATE_VOTE_MAX_SPAN_BLOCKS);
        self.cache.retain(|kept, _| *kept >= oldest);
    }

    fn at(&mut self, height: u64) -> io::Result<&Committee> {
        if !self.cache.contains_key(&height) {
            let (governance, registry) = self
                .source
                .ok_or_else(|| invalid(format!("no replayed committee for block {height}")))?;
            let committee = committee_at(governance, registry, height)?;
            self.cache.insert(height, committee);
        }
        Ok(&self.cache[&height])
    }
}

// --------------------------------------------------------------------------
// The rules.

fn recent_block(recent: &[BlockRecord], height: u64) -> Option<&BlockRecord> {
    let first = recent.first()?.header.height;
    let index = usize::try_from(height.checked_sub(first)?).ok()?;
    recent
        .get(index)
        .filter(|block| block.header.height == height)
        .or_else(|| recent.iter().find(|block| block.header.height == height))
}

/// The chain domain an attendance vote is signed in.
pub(crate) struct ChainDomain {
    chain_id: String,
    genesis_hash: String,
    window_ms: u64,
}

impl ChainDomain {
    pub(crate) fn of(genesis: &Genesis) -> Self {
        Self {
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(genesis),
            window_ms: late_vote_window_ms(genesis),
        }
    }
}

/// One attendance vote against the chain: the voted block is one this node
/// holds, the id is that block's, the signer was a member then and the
/// signature is good with its key then. Returns the signer's position in
/// that committee, for ordering.
fn check_attendance_vote(
    domain: &ChainDomain,
    committees: &mut Committees<'_>,
    recent: &[BlockRecord],
    late_vote: &LateBlockVote,
) -> io::Result<usize> {
    let voted_height = late_vote.block_height;
    let validator = late_vote.validator.as_str();
    let block = recent_block(recent, voted_height).ok_or_else(|| {
        invalid(format!(
            "late vote from `{validator}` names block {voted_height}, which this validator does not hold"
        ))
    })?;
    if late_vote.block_id != block.header.block_hash {
        return Err(invalid(format!(
            "late vote from `{validator}` names another block than block {voted_height}"
        )));
    }
    let committee = committees.at(voted_height)?;
    let index = committee.position(validator).ok_or_else(|| {
        invalid(format!(
            "late vote from `{validator}`, who is not in the validator set of block {voted_height}"
        ))
    })?;
    let (algorithm_id, public_key_hex) = committee.key(validator).ok_or_else(|| {
        invalid(format!(
            "late vote from `{validator}`: no key for it at block {voted_height}"
        ))
    })?;
    if &late_vote.algorithm_id != algorithm_id {
        return Err(invalid(format!(
            "late vote from `{validator}` for block {voted_height} has the wrong algorithm"
        )));
    }
    let message = block_attendance_vote_message(
        &domain.chain_id,
        &domain.genesis_hash,
        voted_height,
        &late_vote.block_id,
        validator,
    );
    let verified = hex_to_bytes(public_key_hex)
        .ok()
        .zip(hex_to_bytes(&late_vote.signature_hex).ok())
        .is_some_and(|(public_key, signature)| {
            ml_dsa_65_verify_with_context(
                &public_key,
                &message,
                &signature,
                BLOCK_ATTENDANCE_SIGNATURE_CONTEXT,
            )
        });
    if !verified {
        return Err(invalid(format!(
            "late vote from `{validator}` for block {voted_height} does not verify"
        )));
    }
    Ok(index)
}

/// Every rule a block's time and late votes must meet. `recent` holds the
/// ancestors of the block at `height` in height order: at least its parent,
/// and back to the oldest block a late vote names. `voter_now_ms` is the
/// checking validator's own clock when it is about to vote; a block that is
/// applied or replayed is checked without it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_block_clock_rules(
    genesis: &Genesis,
    committees: &mut Committees<'_>,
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
    if late_votes.is_empty() {
        return Ok(());
    }
    let carrier_committee = committees.at(height)?;
    let validator_count = carrier_committee.validators.len();
    let cap = max_late_votes_per_block(
        validator_count,
        bft_quorum_threshold(validator_count).map_err(invalid_data)?,
    );
    if late_votes.len() > cap {
        return Err(invalid(format!(
            "block {height} carries {} late votes, more than {cap}",
            late_votes.len()
        )));
    }
    let domain = ChainDomain::of(genesis);
    // Votes the blocks in between already carried, read once.
    let carried = recent
        .iter()
        .filter(|carrier| carrier.header.height < height)
        .flat_map(|carrier| {
            carrier.header.late_votes.iter().map(move |vote| {
                (
                    (vote.block_height, vote.validator.as_str()),
                    carrier.header.height,
                )
            })
        })
        .collect::<HashMap<_, _>>();
    let mut last: Option<(u64, usize)> = None;
    for late_vote in late_votes {
        let voted_height = late_vote.block_height;
        let validator = late_vote.validator.as_str();
        if voted_height == 0
            || voted_height >= height
            || height - voted_height > LATE_VOTE_MAX_SPAN_BLOCKS
        {
            return Err(invalid(format!(
                "late vote from `{validator}` for block {voted_height} is outside the {LATE_VOTE_MAX_SPAN_BLOCKS}-block span of block {height}"
            )));
        }
        if !block_clock_active_at(genesis, voted_height) {
            return Err(invalid(format!(
                "late vote from `{validator}` for pre-activation block {voted_height} is not allowed"
            )));
        }
        let voted_time =
            recent_block(recent, voted_height).and_then(|block| block.header.block_time_ms);
        let voted_members = committees.at(voted_height)?.validators.len();
        if !postfiat_types::late_vote_admissible(
            voted_height,
            voted_time,
            voted_members,
            height,
            block_time_ms,
            domain.window_ms,
        ) {
            return Err(invalid(format!(
                "late vote from `{validator}` for block {voted_height} arrives in block {height}, after both the {} blocks and the {} ms window",
                postfiat_types::late_vote_carrier_blocks(voted_members),
                domain.window_ms
            )));
        }
        if let Some(carrier) = carried.get(&(voted_height, validator)) {
            return Err(invalid(format!(
                "late vote from `{validator}` for block {voted_height} is already carried by block {carrier}"
            )));
        }
        let index = check_attendance_vote(&domain, committees, recent, late_vote)?;
        let key = (voted_height, index);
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
/// to the oldest height `voted_heights` names (bounded by the span). A block
/// without late votes reads its parent only.
pub(crate) fn recent_blocks_for(
    store: &NodeStore,
    height: u64,
    voted_heights: impl IntoIterator<Item = u64>,
) -> io::Result<Vec<BlockRecord>> {
    if height <= 1 {
        return Ok(Vec::new());
    }
    let oldest_allowed = height.saturating_sub(LATE_VOTE_MAX_SPAN_BLOCKS).max(1);
    let first = voted_heights
        .into_iter()
        .filter(|voted| *voted >= oldest_allowed && *voted < height)
        .min()
        .unwrap_or(height - 1)
        .min(height - 1);
    let count = usize::try_from(height - first).map_err(invalid_data)?;
    store.read_blocks_window(Some(first), count)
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
    let (governance, registry) =
        validator_set_state_for_block(store, genesis, proposal.block_height)?;
    validate_block_clock_rules(
        genesis,
        &mut Committees::new(&governance, &registry),
        proposal.block_height,
        &recent,
        proposal.block_time_ms,
        &proposal.late_votes,
        voter_now_ms,
    )?;
    // Kept so a later view can re-propose this block. Best effort: a full
    // disk must not make a validator refuse a valid block.
    if let Err(error) = remember_block_clock_fields(store.data_dir(), proposal) {
        eprintln!(
            "WARN block clock fields of block {} not kept: {error}",
            proposal.block_height
        );
    }
    Ok(())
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
/// that breaks a rule even so. It depends only on data every node holds the
/// same, so a node that saw the block at another view than its peers agrees.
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
    let (governance, registry) = validator_set_state_for_block(&store, genesis, height)?;
    validate_block_clock_rules(
        genesis,
        &mut Committees::new(&governance, &registry),
        height,
        &recent,
        certificate.block_time_ms,
        &certificate.late_votes,
        None,
    )
}

/// The check `verify-blocks` runs on every stored block, with the committees
/// replayed at each height. A late vote for a block pruned at or below
/// `history_base_height` (`1..=history_base_height`) cannot be checked again
/// (that block is gone); it was checked when first applied.
pub(crate) fn validate_replayed_block_clock(
    genesis: &Genesis,
    committees: &mut Committees<'_>,
    block: &BlockRecord,
    recent: &[BlockRecord],
    history_base_height: u64,
) -> io::Result<()> {
    // Check presence and full per-block cap before filtering pruned heights.
    validate_block_clock_presence(
        genesis,
        block.header.height,
        block.header.block_time_ms,
        &block.header.late_votes,
    )?;
    if !block.header.late_votes.is_empty() {
        let validator_count = committees.at(block.header.height)?.validators.len();
        let cap = max_late_votes_per_block(
            validator_count,
            bft_quorum_threshold(validator_count).map_err(invalid_data)?,
        );
        if block.header.late_votes.len() > cap {
            return Err(invalid(format!(
                "block {} carries {} late votes, more than {cap}",
                block.header.height,
                block.header.late_votes.len()
            )));
        }
    }
    let late_votes = block
        .header
        .late_votes
        .iter()
        .filter(|late_vote| {
            !(history_base_height > 0
                && (1..=history_base_height).contains(&late_vote.block_height))
        })
        .cloned()
        .collect::<Vec<_>>();
    validate_block_clock_rules(
        genesis,
        committees,
        block.header.height,
        recent,
        block.header.block_time_ms,
        &late_votes,
        None,
    )
}

// --------------------------------------------------------------------------
// The fields a later view must re-propose (finding 8).

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockClockFields {
    pub block_height: u64,
    pub block_time_ms: u64,
    pub late_votes: Vec<LateBlockVote>,
}

impl BlockClockFields {
    pub fn root(&self) -> String {
        block_time_and_late_votes_root(self.block_time_ms, &self.late_votes)
    }
}

fn block_clock_fields_path(data_dir: &Path, height: u64, root: &str) -> PathBuf {
    data_dir
        .join(BLOCK_CLOCK_FIELDS_DIR)
        .join(format!("h{height:020}-{root}.json"))
}

/// Keeps the time and late votes of a proposal this validator proposed or
/// checked, under their root. A proposer at a later view whose timeout
/// certificate fixes this block (by its root) must propose it again with the
/// very same fields, and reads them here.
fn remember_block_clock_fields(data_dir: &Path, proposal: &BlockProposalFile) -> io::Result<()> {
    let Some(block_time_ms) = proposal.block_time_ms else {
        return Ok(());
    };
    keep_block_clock_fields(
        data_dir,
        &BlockClockFields {
            block_height: proposal.block_height,
            block_time_ms,
            late_votes: proposal.late_votes.clone(),
        },
    )
    .map(|_| ())
}

/// Keeps fields a peer sent, after checking they hash to a root this node was
/// asked for. Returns the root.
pub fn keep_block_clock_fields(data_dir: &Path, fields: &BlockClockFields) -> io::Result<String> {
    let root = fields.root();
    let path = block_clock_fields_path(data_dir, fields.block_height, &root);
    if !path.exists() {
        std::fs::create_dir_all(data_dir.join(BLOCK_CLOCK_FIELDS_DIR))?;
        atomic_write(&path, serde_json::to_vec(fields).map_err(invalid_data)?)?;
    }
    prune_height_files(
        &data_dir.join(BLOCK_CLOCK_FIELDS_DIR),
        fields.block_height.saturating_sub(POOL_KEEP_BLOCKS),
    );
    Ok(root)
}

/// The fields this node kept for the block at `height` with this root.
pub fn remembered_block_clock_fields(
    data_dir: &Path,
    height: u64,
    root: &str,
) -> io::Result<Option<BlockClockFields>> {
    if root.len() != 96 || !root.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(invalid("block clock root must be 96 hex digits"));
    }
    let path = block_clock_fields_path(data_dir, height, root);
    if !path.exists() {
        return Ok(None);
    }
    let fields: BlockClockFields = read_json_file(&path, "block clock fields")?;
    if fields.block_height != height || fields.root() != root {
        return Err(invalid(format!(
            "remembered block clock fields `{}` do not match their name",
            path.display()
        )));
    }
    Ok(Some(fields))
}

/// The height and root of the block a timeout certificate fixes, when the
/// next proposal must carry it with its block clock fields.
pub fn required_block_clock_root(
    timeout_certificate_file: Option<&Path>,
    height: u64,
) -> io::Result<Option<String>> {
    let Some(path) = timeout_certificate_file else {
        return Ok(None);
    };
    let certificate = read_block_timeout_certificate_file(path)?;
    Ok(certificate
        .consensus_v2_certificate
        .as_ref()
        .and_then(|certificate| certificate.high_qc.as_ref())
        .map(|qc| &qc.block)
        .filter(|block| block.height == height)
        .and_then(|block| block.time_and_late_votes_root.clone()))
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

// --------------------------------------------------------------------------
// The proposer's choice.

/// Sets the proposal's time and late votes from the activation height on:
/// the time is this validator's clock, raised to one millisecond after the
/// parent's time when the clock is behind it; the late votes are the pool's
/// votes that pass the rules and that this node's copy of the voted block
/// does not already count, ordered by height and then by the voted block's
/// validator order, cut at the per-block cap. A proposal at a later view
/// whose timeout certificate fixes the block re-uses that block's fields.
pub(crate) fn stamp_block_proposal(
    store: &NodeStore,
    genesis: &Genesis,
    proposal: &mut BlockProposalFile,
    timeout_certificate_file: Option<&Path>,
) -> io::Result<()> {
    if !block_clock_active_at(genesis, proposal.block_height) {
        return Ok(());
    }
    if let Some(root) = required_block_clock_root(timeout_certificate_file, proposal.block_height)?
    {
        let fields = remembered_block_clock_fields(store.data_dir(), proposal.block_height, &root)?
            .ok_or_else(|| {
                invalid(format!(
                    "the timeout certificate fixes block {} with block time and late votes root {root}, which this validator does not hold",
                    proposal.block_height
                ))
            })?;
        proposal.block_time_ms = Some(fields.block_time_ms);
        proposal.late_votes = fields.late_votes;
        return Ok(());
    }
    let height = proposal.block_height;
    // Votes that waited for a block this node now holds.
    if let Err(error) = admit_buffered_late_votes(store.data_dir()) {
        eprintln!("WARN buffered attendance votes not admitted: {error}");
    }
    let mut pool = read_late_vote_pool(store.data_dir())?;
    pool.retain(|vote| {
        vote.block_height < height && height - vote.block_height <= LATE_VOTE_MAX_SPAN_BLOCKS
    });
    pool.truncate(MAX_POOL_CANDIDATES);
    let recent = recent_blocks_for(store, height, pool.iter().map(|vote| vote.block_height))?;
    let parent_time = recent
        .last()
        .filter(|parent| parent.header.height + 1 == height)
        .and_then(|parent| parent.header.block_time_ms);
    let now = unix_now_ms();
    let block_time_ms = match parent_time {
        Some(parent_time) if now <= parent_time => parent_time.saturating_add(1),
        _ => now,
    };
    let (governance, registry) = validator_set_state_for_block(store, genesis, height)?;
    let mut committees = Committees::new(&governance, &registry);
    let mut chosen = Vec::new();
    for vote in pool {
        let counted = recent_block(&recent, vote.block_height)
            .is_some_and(|block| counted_in_certificate(block, &vote.validator));
        if counted {
            continue;
        }
        // Each candidate alone must pass every rule this block will be held to.
        let single = std::slice::from_ref(&vote);
        if validate_block_clock_rules(
            genesis,
            &mut committees,
            height,
            &recent,
            Some(block_time_ms),
            single,
            None,
        )
        .is_err()
        {
            continue;
        }
        let index = committees
            .at(vote.block_height)?
            .position(&vote.validator)
            .unwrap_or(usize::MAX);
        chosen.push(((vote.block_height, index), vote));
    }
    chosen.sort_by_key(|(key, _)| *key);
    chosen.dedup_by(|right, left| right.0 == left.0);
    let validator_count = committees.at(height)?.validators.len();
    chosen.truncate(max_late_votes_per_block(
        validator_count,
        bft_quorum_threshold(validator_count).map_err(invalid_data)?,
    ));
    proposal.block_time_ms = Some(block_time_ms);
    proposal.late_votes = chosen.into_iter().map(|(_, vote)| vote).collect();
    if let Err(error) = remember_block_clock_fields(store.data_dir(), proposal) {
        eprintln!("WARN block clock fields of block {height} not kept: {error}");
    }
    prune_height_files(
        &store.data_dir().join(LATE_VOTE_POOL_DIR),
        height.saturating_sub(POOL_KEEP_BLOCKS),
    );
    Ok(())
}

// --------------------------------------------------------------------------
// This validator's own attendance votes (finding 4).

fn attendance_voted_path(data_dir: &Path, height: u64, block_id: &str) -> PathBuf {
    data_dir
        .join(ATTENDANCE_VOTED_DIR)
        .join(format!("h{height:020}-{block_id}"))
}

/// Notes that this validator voted prepare for `block_id` at `height`. Best
/// effort: a failed write costs at most this one attendance vote.
pub fn note_prepare_vote(data_dir: &Path, genesis: &Genesis, height: u64, block_id: &str) {
    if !block_clock_active_at(genesis, height)
        || block_id.len() != 96
        || !block_id.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return;
    }
    let dir = data_dir.join(ATTENDANCE_VOTED_DIR);
    let written = std::fs::create_dir_all(&dir)
        .and_then(|()| atomic_write(attendance_voted_path(data_dir, height, block_id), b""));
    if let Err(error) = written {
        eprintln!("WARN prepare vote for block {height} not noted for attendance: {error}");
    }
    prune_height_files(&dir, height.saturating_sub(POOL_KEEP_BLOCKS));
}

fn sign_attendance_vote(
    genesis: &Genesis,
    signer: &dyn ValidatorSigner,
    validator_id: &str,
    height: u64,
    block_id: &str,
) -> io::Result<LateBlockVote> {
    let key = signer.validator_key(BLOCK_ATTENDANCE_SIGNATURE_CONTEXT, Some(validator_id))?;
    let message = block_attendance_vote_message(
        &genesis.chain_id,
        &genesis_hash(genesis),
        height,
        block_id,
        validator_id,
    );
    let signature = signer.sign(validator_id, BLOCK_ATTENDANCE_SIGNATURE_CONTEXT, &message)?;
    Ok(LateBlockVote {
        block_height: height,
        block_id: block_id.to_string(),
        validator: validator_id.to_string(),
        algorithm_id: key.algorithm_id,
        signature_hex: bytes_to_hex(&signature),
    })
}

/// After this validator applied a block, pushed or pulled: its attendance
/// votes to send, one for each block up to the tip it voted prepare for whose
/// certificates lack its vote, that no block carries yet and that the next
/// block may still carry. A vote is signed once, kept in this validator's own
/// pool and sent again after later applies (at most every
/// `ATTENDANCE_RESEND_INTERVAL_MS`) until it is on chain or out of the
/// window; then its note is deleted.
pub fn own_attendance_votes_to_send(
    data_dir: &Path,
    key_file: &Path,
    validator_id: &str,
) -> io::Result<Vec<LateBlockVote>> {
    // The notes first: with none (the block clock off, or every vote
    // settled) no store is opened.
    let dir = data_dir.join(ATTENDANCE_VOTED_DIR);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let notes = entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let (digits, block_id) = name.to_str()?.strip_prefix('h')?.split_once('-')?;
            Some((
                digits.parse::<u64>().ok()?,
                block_id.to_string(),
                entry.path(),
            ))
        })
        .collect::<Vec<_>>();
    if notes.is_empty() {
        return Ok(Vec::new());
    }
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let tip = store.read_chain_tip()?.height;
    let oldest = tip
        .saturating_add(1)
        .saturating_sub(LATE_VOTE_MAX_SPAN_BLOCKS)
        .max(1);
    let mut noted = BTreeMap::<u64, Vec<(String, PathBuf)>>::new();
    for (height, block_id, path) in notes {
        if height < oldest {
            let _ = std::fs::remove_file(&path);
        } else if height <= tip {
            noted.entry(height).or_default().push((block_id, path));
        }
    }
    let Some(first) = noted.keys().next().copied() else {
        return Ok(Vec::new());
    };
    let count = usize::try_from(tip - first + 1).map_err(invalid_data)?;
    let blocks = store.read_blocks_window(Some(first), count)?;
    let carried = blocks
        .iter()
        .flat_map(|block| block.header.late_votes.iter())
        .filter(|vote| vote.validator == validator_id)
        .map(|vote| vote.block_height)
        .collect::<BTreeSet<_>>();
    let now = unix_now_ms();
    let next_time = blocks
        .last()
        .and_then(|tip| tip.header.block_time_ms)
        .map_or(now, |tip_time| now.max(tip_time.saturating_add(1)));
    let window_ms = late_vote_window_ms(&genesis);
    let next_height = tip
        .checked_add(1)
        .ok_or_else(|| invalid("block height overflow"))?;
    let (governance, registry) = validator_set_state_for_block(&store, &genesis, next_height)?;
    let mut committees = Committees::new(&governance, &registry);
    let mut signer = None;
    let mut votes = Vec::new();
    let mut sent = Vec::new();
    for (height, notes) in noted {
        for (block_id, note) in notes {
            let pending = match recent_block(&blocks, height) {
                Some(block) => {
                    block.header.block_hash == block_id
                        && block_clock_active_at(&genesis, height)
                        && !counted_in_certificate(block, validator_id)
                        && !carried.contains(&height)
                        && postfiat_types::late_vote_admissible(
                            height,
                            block.header.block_time_ms,
                            committees.at(height)?.validators.len(),
                            next_height,
                            next_time,
                            window_ms,
                        )
                }
                None => false,
            };
            if !pending {
                let _ = std::fs::remove_file(&note);
                continue;
            }
            let last_sent = std::fs::read_to_string(&note)
                .ok()
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if votes.len() == MAX_LATE_VOTES_PER_RELAY
                || now.saturating_sub(last_sent) < ATTENDANCE_RESEND_INTERVAL_MS
            {
                continue;
            }
            let pooled = std::fs::read(late_vote_pool_slot(data_dir, height, validator_id))
                .ok()
                .and_then(|bytes| serde_json::from_slice::<LateBlockVote>(&bytes).ok())
                .filter(|vote| vote.block_id == block_id && vote.validator == validator_id);
            let vote = match pooled {
                Some(vote) => vote,
                None => {
                    if signer.is_none() {
                        signer = Some(validator_signer_for(key_file)?);
                    }
                    let active_signer = signer.as_deref().expect("signer set above");
                    let vote = sign_attendance_vote(
                        &genesis,
                        active_signer,
                        validator_id,
                        height,
                        &block_id,
                    )?;
                    // Its own vote: no relay, so no relay budget spent.
                    admit_late_votes_to_pool(data_dir, None, std::slice::from_ref(&vote))?;
                    vote
                }
            };
            votes.push(vote);
            sent.push(note);
        }
    }
    // Stamped when handed out for sending, after any signing: the resend
    // interval runs from then, however long signing took.
    let sent_at = unix_now_ms().to_string();
    for note in sent {
        atomic_write(&note, sent_at.as_bytes())?;
    }
    Ok(votes)
}

// --------------------------------------------------------------------------
// The late vote pool (finding 2).

static RELAY_BUDGET: std::sync::Mutex<BTreeMap<String, (u64, u32)>> =
    std::sync::Mutex::new(BTreeMap::new());

/// One minute of relay budget per sender.
fn take_relay_budget(sender: &str, votes: usize) -> bool {
    let minute = unix_now_ms() / 60_000;
    let Ok(mut budget) = RELAY_BUDGET.lock() else {
        return false;
    };
    let entry = budget.entry(sender.to_string()).or_insert((minute, 0));
    if entry.0 != minute {
        *entry = (minute, 0);
    }
    let votes = u32::try_from(votes).unwrap_or(u32::MAX);
    if entry.1.saturating_add(votes) > MAX_RELAYED_VOTES_PER_SENDER_PER_MINUTE {
        return false;
    }
    entry.1 += votes;
    true
}

/// Keeps attendance votes in this validator's pool. When `sender` is given
/// (a relay), each vote must be the sender's own and the relay is charged to
/// the sender's budget: one per vote without the block clock, as before; with
/// it one per relay and one per vote not already held. A vote for a block
/// this node holds is checked in full before it is kept: the block id is that
/// block's, the signer was a member then, and the signature is good with its
/// key then. A vote for a block at most `EARLY_LATE_VOTE_AHEAD_BLOCKS` above
/// the tip waits in a buffer and is checked in full the same way when
/// `admit_buffered_late_votes` admits it after the block arrives. A vote that
/// fails is dropped; it cannot take the place of a real one. Returns how many
/// entered the pool now.
pub fn admit_late_votes_to_pool(
    data_dir: &Path,
    sender: Option<&str>,
    late_votes: &[LateBlockVote],
) -> io::Result<usize> {
    if late_votes.len() > MAX_LATE_VOTES_PER_RELAY {
        return Err(invalid(format!(
            "at most {MAX_LATE_VOTES_PER_RELAY} late votes are admitted at once"
        )));
    }
    if let Some(sender) = sender {
        if late_votes.iter().any(|vote| vote.validator != sender) {
            return Err(invalid("a validator relays only its own attendance votes"));
        }
    }
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let tip = store.read_chain_tip()?.height;
    // Without the block clock no vote is usable: charged and answered as
    // before, one per vote.
    if genesis.block_clock_activation_height.is_none() {
        if let Some(sender) = sender {
            if !take_relay_budget(sender, late_votes.len()) {
                return Err(invalid(format!(
                    "`{sender}` relayed more than {MAX_RELAYED_VOTES_PER_SENDER_PER_MINUTE} votes this minute"
                )));
            }
        }
        return Ok(0);
    }
    let dir = data_dir.join(LATE_VOTE_POOL_DIR);
    let slot =
        |vote: &LateBlockVote| late_vote_pool_slot(data_dir, vote.block_height, &vote.validator);
    let early_slot = |vote: &LateBlockVote| early_late_vote_slot(data_dir, vote);
    // Cheap checks first: height in range, a plain validator id, the slot
    // still free. Only then read the voted blocks and verify signatures.
    let usable = |vote: &&LateBlockVote| {
        vote.block_height >= 1
            && vote.block_height.saturating_add(LATE_VOTE_MAX_SPAN_BLOCKS) > tip
            && block_clock_active_at(&genesis, vote.block_height)
            && is_plain_validator_id(&vote.validator)
            && !slot(vote).exists()
    };
    let wanted = late_votes
        .iter()
        .filter(usable)
        .filter(|vote| vote.block_height <= tip)
        .collect::<Vec<_>>();
    // A vote for a block just above the tip (sent by a validator that applied
    // it first) waits for the block; it is checked in full when admitted. One
    // per (height, validator) in a relay: the first, as in the pool.
    let mut seen = BTreeSet::new();
    let early = late_votes
        .iter()
        .filter(usable)
        .filter(|vote| {
            vote.block_height > tip
                && vote.block_height - tip <= EARLY_LATE_VOTE_AHEAD_BLOCKS
                && !early_slot(vote).exists()
        })
        .filter(|vote| seen.insert((vote.block_height, vote.validator.as_str())))
        .collect::<Vec<_>>();
    // A relay costs its sender one, and one more for each vote that is not
    // already held here (new, out of range or refused): resending held votes
    // stays cheap, a stream of useless relays does not.
    if let Some(sender) = sender {
        let held = late_votes
            .iter()
            .filter(|vote| {
                vote.block_height.saturating_add(LATE_VOTE_MAX_SPAN_BLOCKS) > tip
                    && vote.block_height <= tip.saturating_add(EARLY_LATE_VOTE_AHEAD_BLOCKS)
                    && is_plain_validator_id(&vote.validator)
                    && (slot(vote).exists() || early_slot(vote).exists())
            })
            .count();
        if !take_relay_budget(sender, 1 + late_votes.len() - held) {
            return Err(invalid(format!(
                "`{sender}` spent its relay budget of {MAX_RELAYED_VOTES_PER_SENDER_PER_MINUTE} this minute"
            )));
        }
    }
    if wanted.is_empty() && early.is_empty() {
        return Ok(0);
    }
    let next_height = tip
        .checked_add(1)
        .ok_or_else(|| invalid("block height overflow"))?;
    let (governance, registry) = validator_set_state_for_block(&store, &genesis, next_height)?;
    let mut committees = Committees::new(&governance, &registry);
    if !early.is_empty() {
        let active = &committees.at(next_height)?.validators;
        buffer_early_late_votes(data_dir, active, &early)?;
    }
    if wanted.is_empty() {
        return Ok(0);
    }
    let mut voted_blocks = Vec::new();
    for height in wanted
        .iter()
        .map(|vote| vote.block_height)
        .collect::<BTreeSet<_>>()
    {
        voted_blocks.extend(store.read_blocks_window(Some(height), 1)?);
    }
    let domain = ChainDomain::of(&genesis);
    std::fs::create_dir_all(&dir)?;
    prune_height_files(&dir, tip.saturating_sub(POOL_KEEP_BLOCKS));
    let mut admitted = 0;
    for vote in wanted {
        // A copy of a vote kept earlier in this relay is not checked again.
        let path = slot(vote);
        if path.exists()
            || check_attendance_vote(&domain, &mut committees, &voted_blocks, vote).is_err()
        {
            continue;
        }
        atomic_write(&path, serde_json::to_vec(vote).map_err(invalid_data)?)?;
        admitted += 1;
    }
    Ok(admitted)
}

fn late_vote_pool_slot(data_dir: &Path, height: u64, validator: &str) -> PathBuf {
    data_dir
        .join(LATE_VOTE_POOL_DIR)
        .join(format!("h{height:020}-{validator}.json"))
}

fn early_late_vote_slot(data_dir: &Path, vote: &LateBlockVote) -> PathBuf {
    data_dir.join(LATE_VOTE_EARLY_DIR).join(format!(
        "h{:020}-{}.json",
        vote.block_height, vote.validator
    ))
}

/// Keeps votes for blocks just above the tip until the blocks arrive: only
/// from members of the active committee (`active`), each no larger than a
/// pool file, and in all at most `MAX_EARLY_LATE_VOTES` or two per active
/// validator, whichever is more (one for each of the two heights).
fn buffer_early_late_votes(
    data_dir: &Path,
    active: &[String],
    early: &[&LateBlockVote],
) -> io::Result<()> {
    let early_dir = data_dir.join(LATE_VOTE_EARLY_DIR);
    std::fs::create_dir_all(&early_dir)?;
    let held = std::fs::read_dir(&early_dir)?
        .flatten()
        .filter(|entry| is_vote_file_name(&entry.file_name()))
        .count();
    let mut room = MAX_EARLY_LATE_VOTES
        .max(active.len().saturating_mul(2))
        .saturating_sub(held);
    for vote in early {
        if room == 0 {
            break;
        }
        if !active.contains(&vote.validator) {
            continue;
        }
        let bytes = serde_json::to_vec(vote).map_err(invalid_data)?;
        if u64::try_from(bytes.len()).map_or(true, |len| len > MAX_POOL_FILE_BYTES) {
            continue;
        }
        atomic_write(early_late_vote_slot(data_dir, vote), bytes)?;
        room -= 1;
    }
    Ok(())
}

/// Admits the buffered votes whose blocks this node now holds (each checked
/// in full, as on arrival) and drops those that can no longer count. Run
/// after an apply; with no vote file in the buffer no store is opened.
/// Returns how many reached the pool.
pub fn admit_buffered_late_votes(data_dir: &Path) -> io::Result<usize> {
    let early_dir = data_dir.join(LATE_VOTE_EARLY_DIR);
    let entries = match std::fs::read_dir(&early_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(error) => return Err(error),
    };
    // Only vote files: never `atomic_write`'s `.{name}…tmp` file, which a
    // connection thread may still be writing.
    let entries = entries
        .flatten()
        .filter(|entry| is_vote_file_name(&entry.file_name()))
        .collect::<Vec<_>>();
    if entries.is_empty() {
        return Ok(0);
    }
    let tip = NodeStore::new(data_dir).read_chain_tip()?.height;
    let mut ready = Vec::new();
    for entry in entries {
        let path = entry.path();
        let vote = entry
            .metadata()
            .ok()
            .filter(|metadata| metadata.len() <= MAX_POOL_FILE_BYTES)
            .and_then(|_| std::fs::read(&path).ok())
            .and_then(|bytes| serde_json::from_slice::<LateBlockVote>(&bytes).ok());
        match vote {
            Some(vote) if vote.block_height > tip => {
                if vote.block_height - tip <= EARLY_LATE_VOTE_AHEAD_BLOCKS {
                    continue;
                }
                let _ = std::fs::remove_file(&path);
            }
            Some(vote) => ready.push((vote, path)),
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
    // A buffered vote is removed once the pool has taken (or refused) it; on
    // an error it stays for the next apply.
    let mut admitted = 0;
    for chunk in ready.chunks(MAX_LATE_VOTES_PER_RELAY) {
        let votes = chunk
            .iter()
            .map(|(vote, _)| vote.clone())
            .collect::<Vec<_>>();
        admitted += admit_late_votes_to_pool(data_dir, None, &votes)?;
        for (_, path) in chunk {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(admitted)
}

/// A pool or buffer entry that holds a vote: `*.json`, not a hidden file.
fn is_vote_file_name(name: &std::ffi::OsStr) -> bool {
    name.to_str()
        .is_some_and(|name| !name.starts_with('.') && name.ends_with(".json"))
}

/// A validator id that is safe as part of a file name.
fn is_plain_validator_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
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
            .map(|metadata| metadata.len() > MAX_POOL_FILE_BYTES)
            .unwrap_or(true)
        {
            continue;
        }
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(vote) = serde_json::from_slice::<LateBlockVote>(&bytes) {
                votes.push(vote);
            }
        }
    }
    votes.sort_by(|left, right| {
        (left.block_height, &left.validator).cmp(&(right.block_height, &right.validator))
    });
    Ok(votes)
}

// --------------------------------------------------------------------------
// Clock offset (decision D4).

/// How far this machine's clock is behind the tip block's time, when it is.
/// A validator whose clock is more than `BLOCK_TIME_MAX_FUTURE_DRIFT_MS`
/// behind refuses every block and is scored absent; more than f of them stall
/// the chain. `status` warns from `CLOCK_BEHIND_WARNING_MS`.
pub fn clock_behind_tip_ms(tip_time_ms: Option<u64>, now_ms: u64) -> Option<u64> {
    tip_time_ms
        .and_then(|tip| tip.checked_sub(now_ms))
        .filter(|behind| *behind > 0)
}

pub fn clock_warning(tip_time_ms: Option<u64>, now_ms: u64) -> Option<String> {
    clock_behind_tip_ms(tip_time_ms, now_ms)
        .filter(|behind| *behind >= CLOCK_BEHIND_WARNING_MS)
        .map(|behind| {
            format!(
                "this machine's clock is {behind} ms behind the last block's time; at {BLOCK_TIME_MAX_FUTURE_DRIFT_MS} ms it refuses every block and is scored absent"
            )
        })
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
    /// False while a later block may still carry a late vote for this one.
    pub window_closed: bool,
    pub in_certificate: Vec<String>,
    pub late_on_chain: Vec<LateAttendance>,
    /// Not in the certificate and not carried yet, while the window is open.
    pub pending: Vec<String>,
    pub absent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ValidatorAttendance {
    pub validator: String,
    /// Blocks in the range whose validator set holds this validator.
    pub member_blocks: u64,
    pub in_certificate: u64,
    pub late_on_chain: u64,
    pub pending: u64,
    pub absent: u64,
    /// (in certificate + late on chain) / closed member blocks, basis points:
    /// the share the 95% rule uses (founder decision D2).
    pub present_bps: u64,
    /// In certificate / closed member blocks, basis points: published beside
    /// the present share, with no threshold of its own.
    pub on_time_bps: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockAttendanceReport {
    pub schema: String,
    pub chain_id: String,
    pub from_height: u64,
    pub to_height: u64,
    pub tip_height: u64,
    pub late_vote_window_ms: u64,
    pub late_vote_max_span_blocks: u64,
    pub validators: Vec<ValidatorAttendance>,
    pub heights: Vec<HeightAttendance>,
}

pub const BLOCK_ATTENDANCE_SCHEMA: &str = "postfiat.block_attendance.v2";

/// Whether no later block can carry a late vote for `block` any more, given
/// the tip: the span is used up, or both the f + 1 blocks after it exist and
/// the tip's time is the window or more after it (a later block has a later
/// time). Before the block clock no block carries late votes at all.
pub fn late_vote_window_closed(
    block_height: u64,
    block_time_ms: Option<u64>,
    validator_count: usize,
    tip_height: u64,
    tip_time_ms: Option<u64>,
    window_ms: u64,
) -> bool {
    if tip_height <= block_height {
        return false;
    }
    if tip_height >= block_height.saturating_add(LATE_VOTE_MAX_SPAN_BLOCKS) {
        return true;
    }
    let blocks_passed =
        tip_height - block_height >= postfiat_types::late_vote_carrier_blocks(validator_count);
    match (block_time_ms, tip_time_ms) {
        (Some(time), Some(tip_time)) => blocks_passed && tip_time.saturating_sub(time) >= window_ms,
        _ => true,
    }
}

/// Per height and validator: in the block's certificate (this node's copy),
/// carried later as a late vote, pending while the window is open, or absent.
/// A validator in both is counted once. Reads blocks only, so a follower or
/// read server that holds the blocks gives the same late and absent answers
/// as a validator; which certificate votes it shows can differ when nodes
/// committed the same block at different views.
pub fn block_attendance(
    data_dir: &Path,
    from_height: u64,
    to_height: Option<u64>,
) -> io::Result<BlockAttendanceReport> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis()?;
    let window_ms = late_vote_window_ms(&genesis);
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
        .saturating_add(LATE_VOTE_MAX_SPAN_BLOCKS)
        .min(tip_height);
    let count = usize::try_from(last_read - from_height + 1).map_err(invalid_data)?;
    let blocks = store.read_blocks_window(Some(from_height), count)?;
    let tip_time_ms = if last_read == tip_height {
        blocks.last().and_then(|block| block.header.block_time_ms)
    } else {
        store
            .read_blocks_window(Some(tip_height), 1)?
            .first()
            .and_then(|block| block.header.block_time_ms)
    };
    let mut late: BTreeMap<(u64, String), u64> = BTreeMap::new();
    for carrier in &blocks {
        for vote in &carrier.header.late_votes {
            late.entry((vote.block_height, vote.validator.clone()))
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
        let window_closed = late_vote_window_closed(
            height,
            block.header.block_time_ms,
            block.header.certificate.validators.len(),
            tip_height,
            tip_time_ms,
            window_ms,
        );
        let mut row = HeightAttendance {
            height,
            block_hash: block.header.block_hash.clone(),
            block_time_ms: block.header.block_time_ms,
            proposer: block.header.proposer.clone(),
            window_closed,
            in_certificate: Vec::new(),
            late_on_chain: Vec::new(),
            pending: Vec::new(),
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
                    pending: 0,
                    absent: 0,
                    present_bps: 0,
                    on_time_bps: 0,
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
            } else if !window_closed {
                entry.pending += 1;
                row.pending.push(validator.clone());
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
            let closed = entry.in_certificate + entry.late_on_chain + entry.absent;
            entry.present_bps = (entry.in_certificate + entry.late_on_chain)
                .saturating_mul(10_000)
                .checked_div(closed)
                .unwrap_or(0);
            entry.on_time_bps = entry
                .in_certificate
                .saturating_mul(10_000)
                .checked_div(closed)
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
        late_vote_window_ms: window_ms,
        late_vote_max_span_blocks: LATE_VOTE_MAX_SPAN_BLOCKS,
        validators,
        heights,
    })
}

#[cfg(test)]
#[path = "block_clock_tests.rs"]
mod tests;
