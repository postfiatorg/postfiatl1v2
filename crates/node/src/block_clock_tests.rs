use super::*;

const SLOW: &str = "validator-3";

struct Chain {
    genesis: Genesis,
    keys: ValidatorKeyFile,
    registry: ValidatorRegistry,
    validators: Vec<String>,
    blocks: Vec<BlockRecord>,
    /// The vote `SLOW` signed for each block, left out of its certificate.
    late: Vec<LateBlockVote>,
}

fn keys_for(validators: &[String]) -> ValidatorKeyFile {
    ValidatorKeyFile {
        validators: validators
            .iter()
            .enumerate()
            .map(|(index, node_id)| {
                let pair = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(
                    &[u8::try_from(index).expect("small") + 7; 32],
                );
                ValidatorKeyRecord {
                    node_id: node_id.clone(),
                    algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                    public_key_hex: postfiat_crypto_provider::bytes_to_hex(&pair.public_key),
                    private_key_hex: postfiat_crypto_provider::bytes_to_hex(&pair.private_key),
                }
            })
            .collect(),
    }
}

impl Chain {
    fn new() -> Self {
        let mut genesis = Genesis::new_with_validator_count("postfiat-block-clock-test", 4);
        genesis.block_clock_activation_height = Some(1);
        let validators = (0..4)
            .map(|index| format!("validator-{index}"))
            .collect::<Vec<_>>();
        let keys = keys_for(&validators);
        let registry =
            validator_registry_from_keys_for_validators(&keys, &validators).expect("registry");
        Self {
            genesis,
            keys,
            registry,
            validators,
            blocks: Vec::new(),
            late: Vec::new(),
        }
    }

    /// Appends a block with this time and these late votes, certified by
    /// every validator but `SLOW`, and keeps `SLOW`'s vote as a late vote.
    fn push(&mut self, block_time_ms: u64, late_votes: Vec<LateBlockVote>) {
        let height = self.blocks.len() as u64 + 1;
        let mut block = BlockRecord {
            header: BlockHeader {
                height,
                view: 0,
                parent_hash: self.blocks.last().map_or_else(
                    || "genesis".to_string(),
                    |block| block.header.block_hash.clone(),
                ),
                proposer: leader_for_view(&self.validators, height, 0).expect("leader"),
                batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
                batch_id: format!("{height:096}"),
                state_root: "5".repeat(96),
                bridge_exit_root: None,
                pftl_uniswap_receipt_root: None,
                external_lane_export_root: None,
                block_time_ms: Some(block_time_ms),
                late_votes,
                receipt_count: 0,
                certificate_id: String::new(),
                certificate: BlockCertificate {
                    validators: Vec::new(),
                    quorum: 0,
                    registry_root: String::new(),
                    votes: Vec::new(),
                },
                consensus_v2_commit: None,
                block_hash: String::new(),
            },
            receipt_ids: Vec::new(),
            fastpay_pre_state_effects: Vec::new(),
        };
        let (_, mut certificate) = block_certificate(
            &self.genesis,
            &BlockEvidence::from_block(&block),
            &self.keys,
            &self.validators,
        )
        .expect("certificate");
        let position = certificate
            .votes
            .iter()
            .position(|vote| vote.validator == SLOW)
            .expect("slow vote");
        let slow_vote = certificate.votes.remove(position);
        let certificate_id = block_certificate_id(
            &self.genesis,
            &BlockEvidence::from_block(&block),
            &certificate,
        )
        .expect("certificate id");
        block.header.certificate = certificate;
        block.header.certificate_id = certificate_id.clone();
        block.header.block_hash = block_hash(
            &self.genesis,
            &BlockEvidence::from_block(&block),
            &certificate_id,
        )
        .expect("block hash");
        self.late.push(LateBlockVote {
            block_height: height,
            vote: slow_vote,
        });
        self.blocks.push(block);
    }

    fn check(&self, block_time_ms: Option<u64>, late_votes: &[LateBlockVote]) -> io::Result<()> {
        validate_block_clock_rules(
            &self.genesis,
            &self.registry,
            self.blocks.len() as u64 + 1,
            &self.blocks,
            block_time_ms,
            late_votes,
            Some(self.now()),
        )
    }

    fn next_time(&self) -> u64 {
        self.blocks
            .last()
            .and_then(|block| block.header.block_time_ms)
            .unwrap_or(0)
            + 1
    }

    /// The voter's clock in these tests.
    fn now(&self) -> u64 {
        1_000_000
    }
}

fn refused(result: io::Result<()>, expected: &str) {
    let error = result.expect_err("the block must be refused");
    assert!(
        error.to_string().contains(expected),
        "expected `{expected}`, got: {error}"
    );
}

fn three_blocks() -> Chain {
    let mut chain = Chain::new();
    chain.push(100, Vec::new());
    let late = chain.late[0].clone();
    chain.push(200, vec![late]);
    chain.push(300, Vec::new());
    chain
}

#[test]
fn a_block_time_must_follow_its_parent_and_not_run_ahead_of_the_voter() {
    let chain = three_blocks();
    // Equal to the parent's time, and below it: refused.
    refused(
        chain.check(Some(300), &[]),
        "is not after its parent's time 300 ms",
    );
    refused(
        chain.check(Some(299), &[]),
        "is not after its parent's time 300 ms",
    );
    // One millisecond after the parent: accepted.
    chain.check(Some(301), &[]).expect("parent + 1 ms");
    // Up to the bound ahead of the voter's clock: accepted; one more: refused.
    let limit = chain.now() + BLOCK_TIME_MAX_FUTURE_DRIFT_MS;
    chain.check(Some(limit), &[]).expect("exactly at the bound");
    refused(
        chain.check(Some(limit + 1), &[]),
        "more than 10000 ms ahead of this validator's clock",
    );
    // Applied or replayed blocks are not held to the voter's clock.
    validate_block_clock_rules(
        &chain.genesis,
        &chain.registry,
        4,
        &chain.blocks,
        Some(limit + 1),
        &[],
        None,
    )
    .expect("no clock bound when applying");
}

#[test]
fn the_block_clock_fields_follow_the_activation_height_exactly() {
    let mut genesis = Genesis::new_with_validator_count("postfiat-block-clock-test", 4);
    validate_block_clock_presence(&genesis, 5, None, &[]).expect("off: no fields");
    refused(
        validate_block_clock_presence(&genesis, 5, Some(1), &[]),
        "before the block clock activation height",
    );
    genesis.block_clock_activation_height = Some(5);
    validate_block_clock_presence(&genesis, 4, None, &[]).expect("below activation");
    refused(
        validate_block_clock_presence(&genesis, 4, Some(1), &[]),
        "before the block clock activation height",
    );
    refused(
        validate_block_clock_presence(&genesis, 5, None, &[]),
        "omits its block time",
    );
    refused(
        validate_block_clock_presence(&genesis, 5, Some(0), &[]),
        "block time zero",
    );
    validate_block_clock_presence(&genesis, 5, Some(1), &[]).expect("activated");
    genesis.block_clock_activation_height = Some(0);
    assert!(
        genesis.validate().is_err(),
        "activation height zero is refused"
    );
}

#[test]
fn a_late_vote_is_carried_once_and_only_when_it_is_real() {
    let chain = three_blocks();
    let time = Some(chain.next_time());
    // The slow vote for block 3 and for block 1... block 1's was carried by
    // block 2 already.
    let for_three = chain.late[2].clone();
    chain
        .check(time, std::slice::from_ref(&for_three))
        .expect("a real late vote");
    refused(
        chain.check(time, std::slice::from_ref(&chain.late[0])),
        "is already carried by block 2",
    );

    // Forged: one signature byte changed.
    let mut forged = for_three.clone();
    let flipped = if forged.vote.signature_hex.starts_with('0') {
        "1"
    } else {
        "0"
    };
    forged.vote.signature_hex.replace_range(0..1, flipped);
    refused(chain.check(time, &[forged]), "does not verify");

    // Duplicated in one block.
    refused(
        chain.check(time, &[for_three.clone(), for_three.clone()]),
        "duplicated or not in height and validator order",
    );

    // The vote for block 3 presented as a vote for block 2: the signature is
    // over block 3, so it does not verify for block 2.
    let mut wrong_height = for_three.clone();
    wrong_height.block_height = 2;
    refused(chain.check(time, &[wrong_height]), "does not verify");

    // Heights outside the window: the carrying block itself, a later one,
    // zero, and more than the window back.
    for height in [4, 5, 0] {
        let mut outside = for_three.clone();
        outside.block_height = height;
        refused(chain.check(time, &[outside]), "-block window of block 4");
    }

    // A validator outside the block's validator set.
    let mut stranger = for_three.clone();
    stranger.vote.validator = "validator-9".to_string();
    refused(
        chain.check(time, &[stranger]),
        "not in the validator set of block 3",
    );

    // A vote that is already in the block's certificate.
    let counted = LateBlockVote {
        block_height: 3,
        vote: chain.blocks[2].header.certificate.votes[0].clone(),
    };
    refused(
        chain.check(time, &[counted]),
        "already in that block's certificate",
    );

    // A vote for a block this validator does not hold.
    let mut unknown = for_three;
    unknown.block_height = 3;
    refused(
        validate_block_clock_rules(
            &chain.genesis,
            &chain.registry,
            4,
            &chain.blocks[..2],
            time,
            &[unknown],
            None,
        ),
        "which this validator does not hold",
    );
}

#[test]
fn late_votes_older_than_the_window_are_refused() {
    let mut chain = Chain::new();
    for height in 1..=LATE_VOTE_WINDOW_BLOCKS + 1 {
        chain.push(height * 10, Vec::new());
    }
    let height = chain.blocks.len() as u64 + 1;
    let first = chain.late[0].clone();
    let oldest_in_window =
        chain.late[usize::try_from(height - LATE_VOTE_WINDOW_BLOCKS - 1).expect("index")].clone();
    assert_eq!(
        oldest_in_window.block_height,
        height - LATE_VOTE_WINDOW_BLOCKS
    );
    let time = Some(chain.next_time());
    chain
        .check(time, &[oldest_in_window])
        .expect("the oldest height in the window");
    refused(chain.check(time, &[first]), "-block window of block 18");
}

#[test]
fn the_vote_root_binds_the_time_and_every_late_vote() {
    let chain = three_blocks();
    let late = chain.late[2].clone();
    let base = postfiat_types::block_time_and_late_votes_root(500, std::slice::from_ref(&late));
    assert_ne!(
        base,
        postfiat_types::block_time_and_late_votes_root(501, std::slice::from_ref(&late))
    );
    assert_ne!(
        base,
        postfiat_types::block_time_and_late_votes_root(500, &[])
    );
    let mut other = late.clone();
    other.block_height = 2;
    assert_ne!(
        base,
        postfiat_types::block_time_and_late_votes_root(500, &[other])
    );
    // And a block's hash and vote message change with it.
    let block = &chain.blocks[1];
    let mut moved = block.clone();
    moved.header.block_time_ms = Some(201);
    assert_ne!(
        block_hash(
            &chain.genesis,
            &BlockEvidence::from_block(block),
            &block.header.certificate_id
        )
        .expect("hash"),
        block_hash(
            &chain.genesis,
            &BlockEvidence::from_block(&moved),
            &block.header.certificate_id
        )
        .expect("hash")
    );
    // A block in the chain still verifies its own certificate.
    let registry_root = block.header.certificate.registry_root.clone();
    for vote in &block.header.certificate.votes {
        verify_block_certificate_vote(
            &chain.genesis,
            block,
            &chain.registry,
            vote,
            &vote.validator,
            &registry_root,
        )
        .expect("certificate vote over the time and late votes");
        assert!(verify_block_certificate_vote(
            &chain.genesis,
            &moved,
            &chain.registry,
            vote,
            &vote.validator,
            &registry_root,
        )
        .is_err());
    }
}

#[test]
fn the_pool_keeps_one_vote_per_height_and_validator_and_drops_nonsense() {
    let chain = three_blocks();
    let dir = std::env::temp_dir().join(format!(
        "postfiat-late-vote-pool-{}-{}",
        std::process::id(),
        unix_now_ms()
    ));
    crate::lifecycle_queries::init_with_genesis(
        dir.clone(),
        "validator-0".to_string(),
        chain.genesis.clone(),
    )
    .expect("a node data directory with four validators");
    let late = chain.late[2].clone();
    assert_eq!(
        admit_late_votes_to_pool(&dir, std::slice::from_ref(&late)).expect("admit"),
        1
    );
    assert_eq!(
        admit_late_votes_to_pool(&dir, std::slice::from_ref(&late)).expect("admit"),
        0
    );
    let mut path_trick = late.clone();
    path_trick.vote.validator = "../escape".to_string();
    let mut zero = late.clone();
    zero.block_height = 0;
    let mut refusal = late.clone();
    refusal.vote.accept = false;
    let mut stranger = late.clone();
    stranger.vote.validator = "validator-9".to_string();
    assert_eq!(
        admit_late_votes_to_pool(&dir, &[path_trick, zero, refusal, stranger]).expect("admit"),
        0
    );
    assert_eq!(read_late_vote_pool(&dir).expect("read pool"), vec![late]);
    std::fs::remove_dir_all(&dir).expect("cleanup");
}
