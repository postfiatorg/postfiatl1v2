// Block clock and late votes (decision 4 of 30 November 2026).
//
// From `Genesis::block_clock_activation_height` on (a consensus v2 chain
// only), every block carries:
//
// - `block_time_ms`: the proposer's clock in milliseconds since the Unix
//   epoch. A voter refuses a block whose time is not strictly greater than its
//   parent's, or is more than `BLOCK_TIME_MAX_FUTURE_DRIFT_MS` ahead of the
//   voter's own clock. There is no lower bound: a proposer at a later view
//   must be able to re-propose a locked block with its original time.
// - `late_votes`: attendance votes for earlier blocks that the validator did
//   not get into that block's certificate. An attendance vote is a signature,
//   under its own ML-DSA context, over the chain, the height and the block id
//   (the consensus v2 block id, which is the same at every view). It is
//   attendance evidence only: it never changes which block is final or what
//   it did.
//
// A late vote for block B counts when the block that carries it is one of the
// f + 1 blocks after B (f = (n - 1) / 3 for the n validators at B), or its time
// is at most `Genesis::late_vote_window_ms` after B's time (founder decisions
// D1 and of 1 December: 30 s for a new chain). Either admits it; never more
// than `LATE_VOTE_MAX_SPAN_BLOCKS` blocks after B. f + 1 consecutive leaders
// include an honest one, so one Byzantine proposer cannot hide a rival's vote.
//
// Milliseconds, not seconds: blocks are made in well under a second (0.44 s
// median at six validators on one machine). With whole seconds, "strictly
// greater than the parent" would push the chain clock ahead of real time by
// up to a second a block, and the future bound would then stall the chain.

/// How far a block's time may be ahead of the voter's own clock.
pub const BLOCK_TIME_MAX_FUTURE_DRIFT_MS: u64 = 10_000;

/// The late-vote window of a new chain (founder decision D1): 30 seconds.
pub const DEFAULT_LATE_VOTE_WINDOW_MS: u64 = 30_000;

/// The largest late-vote window a genesis may set.
pub const MAX_LATE_VOTE_WINDOW_MS: u64 = 600_000;

/// However many blocks the time window spans, a late vote is carried at most
/// this many blocks after the block it is for. It bounds what a validator
/// reads to check a block, the per-block cap, and the history it must keep.
pub const LATE_VOTE_MAX_SPAN_BLOCKS: u64 = 64;

/// The ML-DSA context of an attendance vote. No other message is signed
/// under it.
pub const BLOCK_ATTENDANCE_SIGNATURE_CONTEXT: &[u8] = b"postfiat-l1-v2/block-attendance/v1";
pub const BLOCK_ATTENDANCE_MESSAGE_DOMAIN: &str = "postfiat.block_attendance_vote.v1";

/// A validator's signed statement that it verified the block `block_id` at
/// `block_height`, carried by a later block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LateBlockVote {
    pub block_height: u64,
    /// The block's id: its consensus v2 block id, the same at every view.
    pub block_id: String,
    pub validator: String,
    pub algorithm_id: String,
    pub signature_hex: String,
}

/// The bytes an attendance vote signs: chain, genesis, height, block id and
/// the signer. No view, proposer or certificate: every node holds the same.
pub fn block_attendance_vote_message(
    chain_id: &str,
    genesis_hash: &str,
    block_height: u64,
    block_id: &str,
    validator: &str,
) -> Vec<u8> {
    serde_json::to_vec(&(
        BLOCK_ATTENDANCE_MESSAGE_DOMAIN,
        chain_id,
        genesis_hash,
        block_height,
        block_id,
        validator,
    ))
    .expect("attendance message serializes")
}

pub fn block_clock_active_at(genesis: &Genesis, height: u64) -> bool {
    genesis
        .block_clock_activation_height
        .is_some_and(|activation| height >= activation)
}

/// How many blocks after a block may carry its late votes regardless of time:
/// f + 1, with f = (n - 1) / 3 the fault tolerance of the n validators at the
/// voted block. Never more than the span.
pub fn late_vote_carrier_blocks(validator_count: usize) -> u64 {
    let f = validator_count.saturating_sub(1) / 3;
    u64::try_from(f + 1)
        .unwrap_or(u64::MAX)
        .min(LATE_VOTE_MAX_SPAN_BLOCKS)
}

/// Whether a block at `carrier_height` with time `carrier_time_ms` may carry
/// a late vote for the block at `voted_height` (time `voted_time_ms`, absent
/// before the block clock) whose committee has `validator_count` members.
pub fn late_vote_admissible(
    voted_height: u64,
    voted_time_ms: Option<u64>,
    validator_count: usize,
    carrier_height: u64,
    carrier_time_ms: u64,
    window_ms: u64,
) -> bool {
    if carrier_height <= voted_height || carrier_height - voted_height > LATE_VOTE_MAX_SPAN_BLOCKS {
        return false;
    }
    carrier_height - voted_height <= late_vote_carrier_blocks(validator_count)
        || voted_time_ms.is_some_and(|voted| carrier_time_ms.saturating_sub(voted) <= window_ms)
}

/// The chain's late-vote window in milliseconds.
pub fn late_vote_window_ms(genesis: &Genesis) -> u64 {
    genesis
        .late_vote_window_ms
        .unwrap_or(DEFAULT_LATE_VOTE_WINDOW_MS)
}

/// The most late votes one block may carry: every validator outside a quorum,
/// for every block a late vote can come from (the f + 1 blocks and the time
/// window together never reach past `LATE_VOTE_MAX_SPAN_BLOCKS`). A proposer
/// orders them by height and then by the voted block's validator order, so
/// the cut is the same for all.
pub fn max_late_votes_per_block(validator_count: usize, quorum: usize) -> usize {
    validator_count.saturating_sub(quorum).max(1) * LATE_VOTE_MAX_SPAN_BLOCKS as usize
}

/// The commitment over a block's time and late votes. Every block hash,
/// proposal hash, proposal signature and vote from the activation height on
/// binds it, so changing either the time or a single late vote changes what
/// the quorum signed.
pub fn block_time_and_late_votes_root(block_time_ms: u64, late_votes: &[LateBlockVote]) -> String {
    let encoded = serde_json::to_vec(&(
        "postfiat.block_time_and_late_votes.v2",
        block_time_ms,
        late_votes,
    ))
    .expect("late votes serialize");
    postfiat_crypto_provider::hash_hex("postfiat.block_time_and_late_votes.v2", &encoded)
}

/// `block_time_and_late_votes_root` for a block with a time; `None` without one.
pub fn block_time_and_late_votes_root_for(
    block_time_ms: Option<u64>,
    late_votes: &[LateBlockVote],
) -> Option<String> {
    block_time_ms.map(|time| block_time_and_late_votes_root(time, late_votes))
}
