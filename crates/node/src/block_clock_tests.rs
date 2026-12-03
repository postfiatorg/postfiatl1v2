use super::*;
use postfiat_types::{
    ValidatorRegistryEntry, ValidatorRegistryUpdateRecord, DEFAULT_LATE_VOTE_WINDOW_MS,
};

const SLOW: &str = "validator-3";
const WINDOW: u64 = DEFAULT_LATE_VOTE_WINDOW_MS;

fn key_pair(seed: u8) -> postfiat_crypto_provider::MlDsa65KeyPair {
    postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(&[seed; 32])
}

fn record(node_id: &str, seed: u8) -> ValidatorRegistryRecord {
    ValidatorRegistryRecord {
        node_id: node_id.to_string(),
        algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: bytes_to_hex(&key_pair(seed).public_key),
    }
}

fn seed_of(index: usize) -> u8 {
    u8::try_from(index).expect("small") + 7
}

/// A consensus v2 chain with the block clock from block 1, four validators,
/// blocks whose certificates hold every validator but `SLOW`.
struct Chain {
    genesis: Genesis,
    governance: GovernanceState,
    registry: ValidatorRegistry,
    blocks: Vec<BlockRecord>,
}

impl Chain {
    fn new() -> Self {
        let mut genesis = Genesis::new_with_validator_count("postfiat-block-clock-test", 4);
        genesis.consensus_v2_activation_height = Some(1);
        genesis.block_clock_activation_height = Some(1);
        genesis.late_vote_window_ms = Some(WINDOW);
        genesis.validate().expect("valid genesis");
        let registry = ValidatorRegistry {
            validators: (0..4)
                .map(|index| record(&format!("validator-{index}"), seed_of(index)))
                .collect(),
        };
        Self {
            genesis,
            governance: GovernanceState::new(4),
            registry,
            blocks: Vec::new(),
        }
    }

    fn push(&mut self, block_time_ms: u64, late_votes: Vec<LateBlockVote>) {
        let height = self.blocks.len() as u64 + 1;
        let votes = ["validator-0", "validator-1", "validator-2"]
            .iter()
            .map(|validator| BlockCertificateVote {
                vote_id: format!("vote-{validator}-{height}"),
                validator: validator.to_string(),
                accept: true,
                algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                registry_root: String::new(),
                public_key_hex: String::new(),
                signature_hex: "00".to_string(),
            })
            .collect();
        self.blocks.push(BlockRecord {
            header: BlockHeader {
                height,
                view: 0,
                parent_hash: format!("{:096}", height - 1),
                proposer: format!("validator-{}", height % 4),
                batch_kind: BATCH_KIND_TRANSPARENT.to_string(),
                batch_id: format!("{height:096}"),
                state_root: "5".repeat(96),
                bridge_exit_root: None,
                pftl_uniswap_receipt_root: None,
                external_lane_export_root: None,
                block_time_ms: Some(block_time_ms),
                late_votes,
                receipt_count: 0,
                certificate_id: format!("certificate-{height}"),
                certificate: BlockCertificate {
                    validators: (0..4).map(|index| format!("validator-{index}")).collect(),
                    quorum: 3,
                    registry_root: String::new(),
                    votes,
                },
                consensus_v2_commit: None,
                block_hash: format!("{:096x}", 0xb10c_u64 * 1_000 + height),
            },
            receipt_ids: Vec::new(),
            fastpay_pre_state_effects: Vec::new(),
        });
    }

    /// `validator`'s attendance vote for block `height`, signed with `seed`.
    fn attendance(&self, height: u64, validator: &str, seed: u8) -> LateBlockVote {
        let block_id = self.blocks[usize::try_from(height - 1).expect("index")]
            .header
            .block_hash
            .clone();
        let message = block_attendance_vote_message(
            &self.genesis.chain_id,
            &genesis_hash(&self.genesis),
            height,
            &block_id,
            validator,
        );
        let signature = postfiat_crypto_provider::ml_dsa_65_sign_with_context(
            &key_pair(seed).private_key,
            &message,
            BLOCK_ATTENDANCE_SIGNATURE_CONTEXT,
        )
        .expect("sign");
        LateBlockVote {
            block_height: height,
            block_id,
            validator: validator.to_string(),
            algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
            signature_hex: bytes_to_hex(&signature),
        }
    }

    fn slow(&self, height: u64) -> LateBlockVote {
        self.attendance(height, SLOW, seed_of(3))
    }

    fn check_at(&self, block_time_ms: u64, late_votes: &[LateBlockVote]) -> io::Result<()> {
        validate_block_clock_rules(
            &self.genesis,
            &mut Committees::new(&self.governance, &self.registry),
            self.blocks.len() as u64 + 1,
            &self.blocks,
            Some(block_time_ms),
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

    fn check(&self, late_votes: &[LateBlockVote]) -> io::Result<()> {
        self.check_at(self.next_time(), late_votes)
    }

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

/// Blocks 1-3 one second apart; block 2 carries the slow vote for block 1.
fn three_blocks() -> Chain {
    let mut chain = Chain::new();
    chain.push(100_000, Vec::new());
    let late = chain.slow(1);
    chain.push(101_000, vec![late]);
    chain.push(102_000, Vec::new());
    chain
}

#[test]
fn a_block_time_must_follow_its_parent_and_not_run_ahead_of_the_voter() {
    let chain = three_blocks();
    refused(
        chain.check_at(102_000, &[]),
        "is not after its parent's time 102000 ms",
    );
    refused(
        chain.check_at(101_999, &[]),
        "is not after its parent's time 102000 ms",
    );
    chain.check_at(102_001, &[]).expect("parent + 1 ms");
    let limit = chain.now() + BLOCK_TIME_MAX_FUTURE_DRIFT_MS;
    let mut far = Chain::new();
    far.push(1, Vec::new());
    far.check_at(limit, &[]).expect("exactly at the bound");
    refused(
        far.check_at(limit + 1, &[]),
        "more than 10000 ms ahead of this validator's clock",
    );
    // Applied or replayed blocks are not held to the voter's clock.
    validate_block_clock_rules(
        &far.genesis,
        &mut Committees::new(&far.governance, &far.registry),
        2,
        &far.blocks,
        Some(limit + 1),
        &[],
        None,
    )
    .expect("no clock bound when applying");
}

#[test]
fn the_block_clock_needs_consensus_v2_and_follows_its_activation_height() {
    let mut genesis = Genesis::new_with_validator_count("postfiat-block-clock-test", 4);
    validate_block_clock_presence(&genesis, 5, None, &[]).expect("off: no fields");
    refused(
        validate_block_clock_presence(&genesis, 5, Some(1), &[]),
        "before the block clock activation height",
    );
    genesis.block_clock_activation_height = Some(5);
    assert!(
        genesis.validate().is_err(),
        "the block clock needs consensus v2"
    );
    genesis.consensus_v2_activation_height = Some(5);
    genesis
        .validate()
        .expect("consensus v2 from the same height");
    validate_block_clock_presence(&genesis, 4, None, &[]).expect("below activation");
    refused(
        validate_block_clock_presence(&genesis, 5, None, &[]),
        "omits its block time",
    );
    refused(
        validate_block_clock_presence(&genesis, 5, Some(0), &[]),
        "block time zero",
    );
    genesis.late_vote_window_ms = Some(0);
    assert!(genesis.validate().is_err(), "a zero window is refused");
    genesis.late_vote_window_ms = Some(postfiat_types::MAX_LATE_VOTE_WINDOW_MS + 1);
    assert!(
        genesis.validate().is_err(),
        "a window above the maximum is refused"
    );
}

#[test]
fn a_late_vote_counts_in_the_f_plus_one_next_blocks_or_within_the_time_window() {
    // Four validators: f = 1, so the two blocks after a block may always
    // carry its late votes; later blocks only inside the 30 s window.
    assert_eq!(postfiat_types::late_vote_carrier_blocks(4), 2);
    let mut slow_chain = Chain::new();
    slow_chain.push(100_000, Vec::new());
    slow_chain.push(400_000, Vec::new());
    // Block 3, ten minutes after block 1: the second block after it.
    slow_chain
        .check_at(700_000, &[slow_chain.slow(1)])
        .expect("within the f + 1 blocks, whatever the time");
    slow_chain.push(700_000, Vec::new());
    refused(
        slow_chain.check_at(900_000, &[slow_chain.slow(1)]),
        "after both the 2 blocks and the 30000 ms window",
    );
    let mut fast = Chain::new();
    fast.push(100_000, Vec::new());
    fast.push(101_000, Vec::new());
    fast.push(102_000, Vec::new());
    fast.check_at(130_000, &[fast.slow(1)])
        .expect("the third block after, exactly at the window");
    refused(
        fast.check_at(130_001, &[fast.slow(1)]),
        "after both the 2 blocks and the 30000 ms window",
    );
}

#[test]
fn the_f_plus_one_rule_grows_with_the_committee() {
    assert_eq!(postfiat_types::late_vote_carrier_blocks(1), 1);
    assert_eq!(postfiat_types::late_vote_carrier_blocks(6), 2);
    assert_eq!(postfiat_types::late_vote_carrier_blocks(16), 6);
    assert_eq!(postfiat_types::late_vote_carrier_blocks(25), 9);
    assert_eq!(
        postfiat_types::late_vote_carrier_blocks(1_000),
        LATE_VOTE_MAX_SPAN_BLOCKS
    );
}

#[test]
fn no_late_vote_is_carried_more_than_64_blocks_after_its_block() {
    // Finding 7 of the re-check: one block every millisecond, so the time
    // window admits every height; only the span refuses the oldest.
    let mut chain = Chain::new();
    for height in 1..=LATE_VOTE_MAX_SPAN_BLOCKS + 1 {
        chain.push(100_000 + height, Vec::new());
    }
    let carrier = chain.blocks.len() as u64 + 1;
    assert_eq!(carrier, LATE_VOTE_MAX_SPAN_BLOCKS + 2);
    let time = chain.next_time();
    // Block 2 is exactly 64 blocks back: admitted.
    chain
        .check_at(time, &[chain.slow(2)])
        .expect("64 blocks back");
    // Block 1 is 65 blocks back, 65 ms earlier: refused by the span alone.
    refused(
        chain.check_at(time, &[chain.slow(1)]),
        "outside the 64-block span of block 66",
    );
    assert!(!postfiat_types::late_vote_admissible(
        1,
        Some(100_001),
        4,
        66,
        time,
        WINDOW
    ));
    assert!(postfiat_types::late_vote_admissible(
        2,
        Some(100_002),
        4,
        66,
        time,
        WINDOW
    ));
}

#[test]
fn a_late_vote_is_carried_once_and_only_when_it_is_real() {
    let chain = three_blocks();
    let for_three = chain.slow(3);
    chain
        .check(std::slice::from_ref(&for_three))
        .expect("a real late vote");
    refused(
        chain.check(&[chain.slow(1)]),
        "is already carried by block 2",
    );

    let mut forged = for_three.clone();
    let flipped = if forged.signature_hex.starts_with('0') {
        "1"
    } else {
        "0"
    };
    forged.signature_hex.replace_range(0..1, flipped);
    refused(chain.check(&[forged]), "does not verify");

    refused(
        chain.check(&[for_three.clone(), for_three.clone()]),
        "duplicated or not in height and validator order",
    );

    // Signed for block 3, presented as a vote for block 2.
    let mut moved = for_three.clone();
    moved.block_height = 2;
    refused(chain.check(&[moved]), "names another block than block 2");
    // The right block id with the signature for another height.
    let mut wrong_height = chain.slow(2);
    wrong_height.signature_hex = for_three.signature_hex.clone();
    refused(chain.check(&[wrong_height]), "does not verify");

    for height in [4, 5, 0] {
        let mut outside = for_three.clone();
        outside.block_height = height;
        refused(chain.check(&[outside]), "-block span of block 4");
    }

    // A stranger, signing with a key of its own.
    refused(
        chain.check(&[chain.attendance(3, "validator-9", 99)]),
        "not in the validator set of block 3",
    );
    // A member's name with another member's key.
    refused(
        chain.check(&[chain.attendance(3, SLOW, seed_of(1))]),
        "does not verify",
    );
}

#[test]
fn a_late_vote_that_repeats_a_certificate_vote_is_valid_and_counted_once() {
    // Finding 1: whether a vote is in a block's certificate depends on which
    // copy of the block a node holds. No rule may read it.
    let chain = three_blocks();
    let in_certificate = chain.attendance(3, "validator-1", seed_of(1));
    chain
        .check(std::slice::from_ref(&in_certificate))
        .expect("a duplicate of a certificate vote is still a real attendance vote");
}

#[test]
fn the_same_block_committed_at_different_views_gives_the_same_answer() {
    // Finding 1's trace: one node applied block 3 from view 0, the others
    // committed the same block (same id) at view 1 with other certificates.
    let at_view_zero = three_blocks();
    let mut at_view_one = three_blocks();
    let block = &mut at_view_one.blocks[2].header;
    block.view = 1;
    block.proposer = "validator-0".to_string();
    block
        .certificate
        .votes
        .retain(|vote| vote.validator != "validator-1");
    block.certificate_id = "another certificate".to_string();
    let slow = at_view_zero.slow(3);
    let one = at_view_zero.attendance(3, "validator-1", seed_of(1));
    for votes in [vec![slow.clone()], vec![one.clone(), slow.clone()]] {
        assert_eq!(
            at_view_zero.check(&votes).is_ok(),
            at_view_one.check(&votes).is_ok(),
            "{votes:?}"
        );
        at_view_one.check(&votes).expect("valid at both views");
    }
}

#[test]
fn the_cap_scales_with_the_validators_outside_a_quorum() {
    assert_eq!(postfiat_types::max_late_votes_per_block(4, 3), 64);
    assert_eq!(postfiat_types::max_late_votes_per_block(6, 5), 64);
    assert_eq!(postfiat_types::max_late_votes_per_block(25, 17), 8 * 64);
    let chain = three_blocks();
    let too_many = vec![chain.slow(3); 65];
    refused(
        chain.check(&too_many),
        "carries 65 late votes, more than 64",
    );
}

fn rotation(
    subject: &str,
    activation_height: u64,
    old: Option<u8>,
    new: Option<u8>,
) -> ValidatorRegistryUpdateRecord {
    let validators = (0..4)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    let entry = |seed: u8| ValidatorRegistryEntry {
        node_id: subject.to_string(),
        algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
        public_key_hex: bytes_to_hex(&key_pair(seed).public_key),
        active: true,
    };
    let new_validators = if new.is_some() {
        validators.clone()
    } else {
        validators
            .iter()
            .filter(|id| *id != subject)
            .cloned()
            .collect()
    };
    ValidatorRegistryUpdateRecord {
        schema: "postfiat-validator-registry-update-v1".to_string(),
        update_id: format!("{activation_height:096}"),
        chain_id: "postfiat-block-clock-test".to_string(),
        genesis_hash: "0".repeat(96),
        protocol_version: 1,
        instance_id: "1".repeat(96),
        proposal_id: "2".repeat(96),
        certificate_id: "3".repeat(96),
        proposer: "validator-0".to_string(),
        validators: validators.clone(),
        quorum: 3,
        support: validators[..3].to_vec(),
        votes: Vec::new(),
        signed_authorizations: Vec::new(),
        cobalt_authorizations: Vec::new(),
        cobalt_decision_certificate: None,
        activation_height,
        previous_registry_root: "4".repeat(96),
        new_registry_root: "5".repeat(96),
        previous_trust_graph_root: None,
        new_trust_graph_root: None,
        trust_graph_transition_id: None,
        previous_validators: validators,
        new_validators,
        operation: if new.is_some() {
            postfiat_consensus_cobalt::VALIDATOR_REGISTRY_OP_ROTATE_KEY.to_string()
        } else {
            "remove".to_string()
        },
        subject_node_id: subject.to_string(),
        previous_record: old.map(entry),
        new_record: new.map(entry),
    }
}

#[test]
fn a_rotation_or_removal_after_a_block_costs_nobody_its_late_vote() {
    // Finding 6 / decision D5: the slow validator signs for block 3 with its
    // key then. A rotation at height 3 (in force from block 4) and, in a
    // second chain, its removal, change nothing about block 3.
    let base = three_blocks();
    let vote = base.slow(3);
    let mut rotated = three_blocks();
    rotated.registry.validators[3] = record(SLOW, 77);
    rotated.governance.validator_registry_updates.push(rotation(
        SLOW,
        3,
        Some(seed_of(3)),
        Some(77),
    ));
    rotated
        .check(std::slice::from_ref(&vote))
        .expect("the key in force at block 3 verifies");
    refused(
        rotated.check(&[rotated.attendance(3, SLOW, 77)]),
        "does not verify",
    );

    let mut removed = three_blocks();
    removed.registry.validators.truncate(3);
    removed
        .governance
        .validator_registry_updates
        .push(rotation(SLOW, 3, Some(seed_of(3)), None));
    removed.governance.active_validator_count = 3;
    removed.governance.active_validators =
        (0..3).map(|index| format!("validator-{index}")).collect();
    removed
        .check(std::slice::from_ref(&vote))
        .expect("a member at block 3, removed after it, keeps its late vote");

    // Delayed activation: an update recorded now but in force only from a
    // later height leaves the committee of block 3 alone.
    let mut delayed = three_blocks();
    delayed.governance.validator_registry_updates.push(rotation(
        SLOW,
        1_000,
        Some(seed_of(3)),
        Some(78),
    ));
    delayed
        .check(std::slice::from_ref(&vote))
        .expect("delayed rotation");
    let committee = committee_at(&delayed.governance, &delayed.registry, 3).expect("committee");
    assert_eq!(
        committee.key(SLOW).map(|key| key.1.clone()),
        Some(record(SLOW, seed_of(3)).public_key_hex)
    );
}

#[test]
fn verify_blocks_style_replay_uses_the_committee_of_each_voted_block() {
    let mut chain = three_blocks();
    let vote = chain.slow(3);
    chain.push(103_000, vec![vote]);
    // After the chain moved on, the slow validator rotated its key.
    chain.registry.validators[3] = record(SLOW, 77);
    chain
        .governance
        .validator_registry_updates
        .push(rotation(SLOW, 4, Some(seed_of(3)), Some(77)));
    let mut committees = Committees::new(&chain.governance, &chain.registry);
    for index in 0..chain.blocks.len() {
        validate_replayed_block_clock(
            &chain.genesis,
            &mut committees,
            &chain.blocks[index],
            &chain.blocks[..index],
            0,
        )
        .expect("every stored block replays");
    }
    // A history checkpoint above block 3 skips the vote it cannot check.
    validate_replayed_block_clock(&chain.genesis, &mut committees, &chain.blocks[3], &[], 3)
        .expect("pruned below the voted block");
}

#[test]
fn the_vote_root_binds_the_time_and_every_late_vote() {
    let chain = three_blocks();
    let late = chain.slow(3);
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
}

#[test]
fn the_attendance_window_reports_pending_until_both_rules_have_passed() {
    // Finding 9 and the f + 1 rule: four validators, f + 1 = 2.
    let closed = |tip: u64, tip_time: u64| {
        late_vote_window_closed(10, Some(100_000), 4, tip, Some(tip_time), WINDOW)
    };
    assert!(!closed(10, 100_000), "the tip itself");
    assert!(!closed(11, 400_000), "time passed, one block of two");
    assert!(!closed(12, 129_999), "two blocks passed, time not");
    assert!(closed(12, 130_000), "both passed");
    assert!(
        closed(10 + LATE_VOTE_MAX_SPAN_BLOCKS, 100_100),
        "the span used up"
    );
    assert!(
        late_vote_window_closed(10, None, 4, 11, None, WINDOW),
        "before the clock nothing carries a late vote"
    );
}

#[test]
fn the_clock_warning_starts_five_seconds_behind_the_chain() {
    assert_eq!(clock_warning(Some(1_000_000), 1_000_000), None);
    assert_eq!(clock_warning(Some(1_004_999), 1_000_000), None);
    let warning = clock_warning(Some(1_005_000), 1_000_000).expect("warning");
    assert!(warning.contains("5000 ms behind"), "{warning}");
    assert_eq!(
        clock_warning(Some(999_000), 1_000_000),
        None,
        "ahead of the chain is fine"
    );
}

/// Finding 3, as a model (not a network measurement): blocks every
/// `interval_ms`; a late vote for block B reaches the next proposer `delay_ms`
/// after B. It is carried by the first block made after it arrives, if that
/// block is B + 1, or at most the window after B and at most 64 blocks after.
fn carried(interval_ms: u64, delay_ms: u64) -> bool {
    let arrival_block = delay_ms / interval_ms + 1;
    let carrier_time = arrival_block * interval_ms;
    arrival_block == 1 || (carrier_time <= WINDOW && arrival_block <= LATE_VOTE_MAX_SPAN_BLOCKS)
}

#[test]
fn when_a_late_vote_misses_the_window() {
    let intervals = [100, 500, 2_000, 10_000, 300_000];
    let delays = [1_000, 10_000, 29_000, 31_000, 60_000, 299_000];
    for interval in intervals {
        let row = delays
            .iter()
            .map(|delay| {
                format!(
                    "{}s:{}",
                    delay / 1_000,
                    if carried(interval, *delay) {
                        "carried"
                    } else {
                        "LOST"
                    }
                )
            })
            .collect::<Vec<_>>();
        eprintln!(
            "LATE-VOTE MODEL block every {interval} ms: {}",
            row.join(" ")
        );
    }
    // Heartbeat chain (a block every 5 minutes): the next block always qualifies.
    assert!(carried(300_000, 299_000));
    // Busy chain at 0.5 s a block: 29 s carried, 31 s lost.
    assert!(carried(500, 29_000) && !carried(500, 31_000));
    // At 0.1 s a block the 64-block span, not the 30 s window, ends it: 6.4 s.
    assert!(carried(100, 6_000) && !carried(100, 10_000));
}

fn ids(indexes: &[usize]) -> Vec<String> {
    indexes
        .iter()
        .map(|index| format!("validator-{index}"))
        .collect()
}

/// A registry update record with only the fields `committee_at` reads.
fn registry_update(
    subject: &str,
    activation_height: u64,
    previous: &[usize],
    next: &[usize],
    old_seed: Option<u8>,
    new_seed: Option<u8>,
) -> ValidatorRegistryUpdateRecord {
    let mut update = rotation(subject, activation_height, old_seed, new_seed);
    update.update_id = format!("{subject}-{activation_height}-{old_seed:?}-{new_seed:?}");
    update.previous_validators = ids(previous);
    update.new_validators = ids(next);
    update
}

fn key_of(committee: &Committee, validator: &str) -> Option<String> {
    committee.key(validator).map(|(_, key)| key.clone())
}

#[test]
fn committee_at_covers_admission_reactivation_and_two_updates_at_one_height() {
    // Admission: validator-4 joins at height 10 (in force from block 11).
    let mut governance = GovernanceState::new(5);
    let mut registry = ValidatorRegistry {
        validators: (0..5)
            .map(|index| record(&format!("validator-{index}"), seed_of(index)))
            .collect(),
    };
    governance.validator_registry_updates.push(registry_update(
        "validator-4",
        10,
        &[0, 1, 2, 3],
        &[0, 1, 2, 3, 4],
        None,
        Some(seed_of(4)),
    ));
    let at_10 = committee_at(&governance, &registry, 10).expect("committee");
    assert_eq!(
        at_10.validators,
        ids(&[0, 1, 2, 3]),
        "not yet a member at block 10"
    );
    assert_eq!(key_of(&at_10, "validator-4"), None);
    let at_11 = committee_at(&governance, &registry, 11).expect("committee");
    assert_eq!(at_11.validators, ids(&[0, 1, 2, 3, 4]));
    assert_eq!(
        key_of(&at_11, "validator-4"),
        Some(record("validator-4", seed_of(4)).public_key_hex)
    );

    // Reactivation: validator-3 leaves at 20 and comes back with a new key at 30.
    governance.validator_registry_updates.push(registry_update(
        "validator-3",
        20,
        &[0, 1, 2, 3, 4],
        &[0, 1, 2, 4],
        Some(seed_of(3)),
        None,
    ));
    governance.validator_registry_updates.push(registry_update(
        "validator-3",
        30,
        &[0, 1, 2, 4],
        &[0, 1, 2, 3, 4],
        None,
        Some(90),
    ));
    registry.validators[3] = record("validator-3", 90);
    let before = committee_at(&governance, &registry, 15).expect("committee");
    assert_eq!(
        key_of(&before, "validator-3"),
        Some(record("validator-3", seed_of(3)).public_key_hex)
    );
    let away = committee_at(&governance, &registry, 25).expect("committee");
    assert_eq!(away.validators, ids(&[0, 1, 2, 4]));
    assert_eq!(key_of(&away, "validator-3"), None);
    let back = committee_at(&governance, &registry, 31).expect("committee");
    assert_eq!(
        key_of(&back, "validator-3"),
        Some(record("validator-3", 90).public_key_hex)
    );

    // Two updates at one height: validator-1 rotates twice at 40, and
    // validator-2 once. Block 40 still sees both original keys.
    governance.validator_registry_updates.push(registry_update(
        "validator-1",
        40,
        &[0, 1, 2, 3, 4],
        &[0, 1, 2, 3, 4],
        Some(seed_of(1)),
        Some(91),
    ));
    governance.validator_registry_updates.push(registry_update(
        "validator-2",
        40,
        &[0, 1, 2, 3, 4],
        &[0, 1, 2, 3, 4],
        Some(seed_of(2)),
        Some(92),
    ));
    governance.validator_registry_updates.push(registry_update(
        "validator-1",
        40,
        &[0, 1, 2, 3, 4],
        &[0, 1, 2, 3, 4],
        Some(91),
        Some(93),
    ));
    registry.validators[1] = record("validator-1", 93);
    registry.validators[2] = record("validator-2", 92);
    let at_40 = committee_at(&governance, &registry, 40).expect("committee");
    assert_eq!(
        key_of(&at_40, "validator-1"),
        Some(record("validator-1", seed_of(1)).public_key_hex)
    );
    assert_eq!(
        key_of(&at_40, "validator-2"),
        Some(record("validator-2", seed_of(2)).public_key_hex)
    );
    let at_41 = committee_at(&governance, &registry, 41).expect("committee");
    assert_eq!(
        key_of(&at_41, "validator-1"),
        Some(record("validator-1", 93).public_key_hex)
    );
    assert_eq!(
        key_of(&at_41, "validator-2"),
        Some(record("validator-2", 92).public_key_hex)
    );
}

#[test]
fn a_replayed_committee_is_the_one_each_block_was_verified_with() {
    // Finding 9 of the re-check: verify-blocks records the committee it
    // replayed each block with; it never mixes in a later registry.
    let chain = three_blocks();
    let mut committees = Committees::replayed();
    for block in &chain.blocks {
        committees.record(
            block.header.height,
            &block.header.certificate.validators,
            &chain.registry,
        );
    }
    // The carrying block (height 4) was replayed with the same committee.
    committees.record(
        4,
        &chain.blocks[0].header.certificate.validators,
        &chain.registry,
    );
    let vote = chain.slow(3);
    validate_block_clock_rules(
        &chain.genesis,
        &mut committees,
        4,
        &chain.blocks,
        Some(chain.next_time()),
        std::slice::from_ref(&vote),
        None,
    )
    .expect("the replayed committee verifies the vote");
    let mut empty = Committees::replayed();
    let error = validate_block_clock_rules(
        &chain.genesis,
        &mut empty,
        4,
        &chain.blocks,
        Some(chain.next_time()),
        &[vote],
        None,
    )
    .expect_err("no committee recorded");
    assert!(
        error
            .to_string()
            .contains("no replayed committee for block"),
        "{error}"
    );
}

/// Review of 36e1a4c48, point 3: an update refused at activation never
/// applied, so a look-back across its activation height ignores it. Here the
/// refused rotation of validator-0 was signed before validator-4 left at 8
/// and still names it with a key validator-0 never had.
#[test]
fn committee_at_skips_a_refused_registry_update() {
    let mut governance = GovernanceState::new(5);
    let mut registry = ValidatorRegistry {
        validators: (0..5)
            .map(|index| record(&format!("validator-{index}"), seed_of(index)))
            .collect(),
    };
    governance.validator_registry_updates.push(registry_update(
        "validator-4",
        8,
        &[0, 1, 2, 3, 4],
        &[0, 1, 2, 3],
        Some(seed_of(4)),
        None,
    ));
    registry.validators.truncate(4);
    crate::consensus_artifacts::set_active_validator_ids(&mut governance, ids(&[0, 1, 2, 3]))
        .expect("active set");
    let refused = registry_update(
        "validator-0",
        10,
        &[0, 1, 2, 3, 4],
        &[0, 1, 2, 3, 4],
        Some(77),
        Some(78),
    );
    governance
        .refused_validator_registry_update_ids
        .push(refused.update_id.clone());
    governance.validator_registry_updates.push(refused);
    for height in [9, 10, 11] {
        let committee = committee_at(&governance, &registry, height).expect("committee");
        assert_eq!(
            committee.validators,
            ids(&[0, 1, 2, 3]),
            "members at {height}"
        );
        assert_eq!(
            key_of(&committee, "validator-0"),
            Some(record("validator-0", seed_of(0)).public_key_hex),
            "validator-0 key at {height}"
        );
    }
}
