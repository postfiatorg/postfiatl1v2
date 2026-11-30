// Block clock and late votes (decision 4 of 30 November 2026).
//
// From `Genesis::block_clock_activation_height` on, every block carries:
//
// - `block_time_ms`: the proposer's clock in milliseconds since the Unix
//   epoch. A voter refuses a block whose time is not strictly greater than its
//   parent's, or is more than `BLOCK_TIME_MAX_FUTURE_DRIFT_MS` ahead of the
//   voter's own clock.
// - `late_votes`: signed votes for recent blocks that reached a validator
//   after that block's certificate closed. Each one is the very vote the
//   validator signed for that block (the `BlockCertificateVote` of the block
//   certificate), so it adds no new signing rule. They are attendance
//   evidence only: they never change which block is final or what it did.
//
// Milliseconds, not seconds: blocks are made in well under a second (0.44 s
// median at six validators on one machine). With whole seconds, "strictly
// greater than the parent" would push the chain clock ahead of real time by
// up to a second a block, and the future bound would then stall the chain.

/// How far a block's time may be ahead of the voter's own clock.
pub const BLOCK_TIME_MAX_FUTURE_DRIFT_MS: u64 = 10_000;

/// A block at height `H` may carry late votes for heights `H - 16 ..= H - 1`.
/// One block would be enough on an idle chain. On a busy chain the next block
/// can be proposed before a late vote has travelled to its proposer, and the
/// vote would be lost for good; a short window keeps it.
pub const LATE_VOTE_WINDOW_BLOCKS: u64 = 16;

/// The most late votes one block carries. With 25 validators and quorum 17 a
/// height can miss at most 8, so 16 heights miss at most 128.
pub const MAX_LATE_VOTES_PER_BLOCK: usize = 256;

/// One validator's signed vote for the block at `block_height`, carried by a
/// later block. `vote` is exactly the entry that block's certificate would
/// have held had the vote arrived in time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LateBlockVote {
    pub block_height: u64,
    pub vote: BlockCertificateVote,
}

pub fn block_clock_active_at(genesis: &Genesis, height: u64) -> bool {
    genesis
        .block_clock_activation_height
        .is_some_and(|activation| height >= activation)
}

/// The commitment over a block's time and late votes. Every block hash,
/// proposal hash, proposal signature and vote from the activation height on
/// binds it, so changing either the time or a single late vote changes what
/// the quorum signed.
pub fn block_time_and_late_votes_root(block_time_ms: u64, late_votes: &[LateBlockVote]) -> String {
    let encoded = serde_json::to_vec(&(
        "postfiat.block_time_and_late_votes.v1",
        block_time_ms,
        late_votes,
    ))
    .expect("late votes serialize");
    postfiat_crypto_provider::hash_hex("postfiat.block_time_and_late_votes.v1", &encoded)
}

/// `block_time_and_late_votes_root` for a block with a time; `None` without one.
pub fn block_time_and_late_votes_root_for(
    block_time_ms: Option<u64>,
    late_votes: &[LateBlockVote],
) -> Option<String> {
    block_time_ms.map(|time| block_time_and_late_votes_root(time, late_votes))
}
