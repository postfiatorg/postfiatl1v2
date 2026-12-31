//! Exercise the block adapter with actual ML-DSA-87 signers, TCP delivery
//! and durable, independently reopened slot and block stores.
use postfiat_consensus_cobalt::v2::{
    blocks::*,
    slots::{
        IncompleteMarkStatus, RuleCatalog, SettingRule, CHECK_INTERVAL_MS as STEP,
        MAX_CHECKS_PER_BATCH,
    },
    wire::*,
};
use postfiat_crypto_provider::{
    cobalt_coin::CoinSecretShare, sha3_256_bytes, signature, SignatureKeyPair,
    SignatureScheme::MlDsa87,
};
use postfiat_network::cobalt_v2::{CobaltV2Transport, TransportConfig};
use postfiat_node::{
    cobalt_v2_blocks::{BlockNodeConfig, CobaltV2BlockNode},
    cobalt_v2_runtime::NodeConfig,
};
use postfiat_storage::cobalt_v2_store::CobaltV2DiskStore;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

type Node = CobaltV2BlockNode<'static>;
const NOON: u64 = 43_200_000;
const W: u64 = 120_000;
const D: u64 = 900_000;
const WAIT: Duration = Duration::from_secs(120);
// Keys 0..6 sign agreement and 6..12 already sign blocks at genesis.
const REPLACEMENT: usize = 12;
const RELAY: usize = 13;

fn signer(i: usize) -> &'static SignatureKeyPair {
    static KEYS: OnceLock<Vec<SignatureKeyPair>> = OnceLock::new();
    &KEYS.get_or_init(|| {
        (0..=RELAY as u8)
            .map(|i| signature::keygen_from_seed(MlDsa87, &[i; 32]).unwrap())
            .collect()
    })[i]
}

fn public(i: usize) -> PublicKey {
    signer(i).public_key.as_slice().try_into().unwrap()
}

fn id(i: usize) -> ValidatorId {
    ValidatorId::from_public_key(&signer(i).public_key).unwrap()
}

fn chain() -> Chain {
    Chain::new("postfiat-testnet-1", [1; 48], 2).unwrap()
}

fn setup(different: bool) -> BlockNodeConfig {
    let mut ids: Vec<_> = (0..6).map(id).collect();
    ids.sort();
    let common = EssentialSubset::new(ids.clone(), 1, 5).unwrap();
    let mut validators = Vec::new();
    for i in 0..6 {
        let mut subsets = vec![common.clone()];
        if different {
            let other = ids
                .iter()
                .copied()
                .filter(|&v| v != id((i + 1) % 6))
                .collect();
            subsets.push(EssentialSubset::new(other, 1, 4).unwrap());
        }
        validators.push(StartValidator {
            cobalt_public_key: public(i),
            public_key_for_blocks: public(i + 6),
            bridge_public_key: [i as u8 + 1; 64],
            ledger_name: format!("v{}", i + 1),
            first_view: TrustView::new(chain(), id(i), 1, 1, subsets)
                .unwrap()
                .sign(signer(i))
                .unwrap(),
        });
    }
    validators.sort_by_key(StartValidator::validator_id);
    let mut coin_keys: Vec<_> = (0..2)
        .map(|i| {
            let point = CoinSecretShare::from_bytes(&[i as u8 + 1; 32])
                .unwrap()
                .public_key()
                .unwrap();
            let key = CoinKey::new(point, &check_cobalt_coin_key).unwrap();
            StartCoinKey {
                dealer: id(i),
                public_key: key.clone(),
                subsets: vec![StartCoinSubset {
                    subset: common.clone(),
                    commitment: vec![key.clone(), key],
                }],
            }
        })
        .collect();
    coin_keys.sort_by_key(|k| *k.public_key.as_bytes());
    let content = StartContent {
        chain: chain(),
        validators,
        coin_keys,
        w_ms: W,
        d_ms: D,
    };
    BlockNodeConfig {
        start: StartBlock::new(NOON - 6 * STEP, Digest([7; 48]), content).unwrap(),
        initial_rules: [("upgrade".into(), false)].into(),
        initial_settings: [("fee".into(), 0)].into(),
        capabilities: ProgramCapabilities {
            rule_switches: ["upgrade".into()].into(),
            settings: [("fee".into(), (0, 100))].into(),
        },
    }
}

fn config(i: usize, c: &BlockNodeConfig) -> NodeConfig {
    let view = c
        .start
        .content
        .validators
        .iter()
        .find(|v| v.validator_id() == id(i))
        .unwrap()
        .first_view
        .view();
    let catalog = RuleCatalog {
        switches: c.initial_rules.clone(),
        settings: BTreeMap::from([(
            "fee".into(),
            SettingRule {
                initial: 0,
                min: 0,
                max: 100,
                required_switch: None,
                widened: None,
            },
        )]),
    };
    let mut cfg = NodeConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        view.clone(),
        c.start.genesis(catalog),
    );
    cfg.known_keys = (0..6).map(public).collect();
    cfg
}

fn create(dir: &Path, i: usize, c: &BlockNodeConfig) -> std::io::Result<Node> {
    Node::create_new(
        dir.join(i.to_string()),
        config(i, c),
        c.clone(),
        signer(i),
        &check_cobalt_coin_key,
    )
}

fn open(dir: &Path, i: usize, c: &BlockNodeConfig) -> std::io::Result<Node> {
    Node::open_existing(
        dir.join(i.to_string()),
        config(i, c),
        c.clone(),
        signer(i),
        &check_cobalt_coin_key,
    )
}

#[test]
fn unclaimed_block_preparations_are_retryable_only_by_explicit_creation() {
    let c = setup(false);
    for (name, partial) in [
        ("cobalt-v2.blocks.staging", false),
        ("cobalt-v2.blocks.staging", true),
        ("cobalt-v2.blocks", false),
        ("cobalt-v2.blocks", true),
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let root = dir.join("0");
        let interrupted = root.join(name);
        fs::create_dir_all(&interrupted).unwrap();
        if partial {
            fs::write(interrupted.join("start"), [1; 32]).unwrap();
            fs::write(interrupted.join("write.tmp"), b"partial tip").unwrap();
        }
        assert!(open(dir, 0, &c).is_err());
        assert!(interrupted.is_dir());
        assert!(!root.join("cobalt-v2.lock").exists());
        assert!(!root.join("cobalt-v2.snapshot").exists());
        drop(create(dir, 0, &c).unwrap());
        assert!(!root.join("cobalt-v2.blocks.staging").exists());
        assert_eq!(open(dir, 0, &c).unwrap().state().last_height, 0);
    }
}

#[test]
fn failed_first_runtime_after_block_publication_leaves_the_identity_unclaimed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let root = dir.join("0");
    let c = setup(false);
    let mut cfg = config(0, &c);
    cfg.sync_interval = Duration::ZERO;
    let result = Node::create_new(&root, cfg, c.clone(), signer(0), &check_cobalt_coin_key);
    assert!(matches!(result, Err(e) if e.kind() == std::io::ErrorKind::InvalidInput));
    let anchor = fs::read(root.join("cobalt-v2.blocks/start")).unwrap();
    let tip = fs::read(root.join("cobalt-v2.blocks/tip")).unwrap();
    assert_eq!(tip[..8], 0u64.to_be_bytes());
    assert_eq!(tip[24..56], anchor);
    assert_eq!(tip[56..], sha3_256_bytes(&tip[..56]));
    assert!(!root.join("cobalt-v2.snapshot").exists());
    assert!(!root.join("cobalt-v2.lock").exists());
    assert!(open(dir, 0, &c).is_err());

    // A crash while writing the first runtime snapshot has the same retry path.
    fs::write(root.join("cobalt-v2.snapshot.tmp"), b"partial").unwrap();
    drop(create(dir, 0, &c).unwrap());
    assert_eq!(open(dir, 0, &c).unwrap().state().last_height, 0);
}

#[test]
fn claimed_runtime_never_allows_replacing_the_block_store() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let root = dir.join("0");
    let c = setup(false);
    let mut changed = c.clone();
    changed.initial_settings.insert("fee".into(), 1);
    let node = create(dir, 0, &c).unwrap();
    let anchor = fs::read(root.join("cobalt-v2.blocks/start")).unwrap();
    let tip = fs::read(root.join("cobalt-v2.blocks/tip")).unwrap();
    let check_claim = || {
        assert!(create(dir, 0, &changed).is_err());
        assert_eq!(
            fs::read(root.join("cobalt-v2.blocks/start")).unwrap(),
            anchor
        );
        assert_eq!(fs::read(root.join("cobalt-v2.blocks/tip")).unwrap(), tip);
    };
    check_claim();
    drop(node);
    check_claim();
    // The first snapshot can reach disk just before the permanent lock.
    fs::remove_file(root.join("cobalt-v2.lock")).unwrap();
    check_claim();
    drop(open(dir, 0, &c).unwrap());
    // A lock alone means a used identity lost its snapshot (COB-19 (6)).
    fs::remove_file(root.join("cobalt-v2.snapshot")).unwrap();
    check_claim();
    assert!(open(dir, 0, &c).is_err());
}

fn nodes(dir: &Path, c: &BlockNodeConfig) -> Vec<Node> {
    (0..6).map(|i| open(dir, i, c).unwrap()).collect()
}

fn connect(nodes: &mut [Node]) {
    for i in 0..nodes.len() {
        for j in 0..i {
            let addr = nodes[j].runtime().local_addr().unwrap();
            nodes[i]
                .runtime_mut()
                .unwrap()
                .connect(addr, Some(id(j)))
                .unwrap();
        }
    }
    // Dials are asynchronous. Do not broadcast until every connection
    // has proved its identity and can accept signed frames.
    let start = Instant::now();
    while nodes
        .iter()
        .any(|n| n.runtime().peers().count() != nodes.len() - 1)
    {
        for n in &mut *nodes {
            n.runtime_mut().unwrap().poll().unwrap();
        }
        assert!(start.elapsed() < WAIT);
    }
    for n in nodes {
        let members = n.runtime().engine().active_view_members();
        assert!(n.runtime().peers().all(|(_, peer)| members.contains(&peer)));
    }
}

fn poll_until(nodes: &mut [Node], slot: u64, ready: impl Fn(&Node) -> bool) {
    let start = Instant::now();
    while !nodes.iter().all(&ready) {
        assert!(
            start.elapsed() < WAIT,
            "TCP stalled at slot {slot}: {:?}",
            nodes
                .iter()
                .map(|n| (
                    n.runtime().engine().lowest_unratified_slot(),
                    n.runtime().engine().first_incomplete_time(),
                    n.runtime().traffic()
                ))
                .collect::<Vec<_>>()
        );
        for n in &mut *nodes {
            let rt = n.runtime_mut().unwrap();
            rt.poll().unwrap();
            for (q, r) in rt.engine().awaiting_binary_coins(slot) {
                rt.deliver_binary_coin(slot, q, r, true).unwrap();
            }
        }
    }
}

fn propose_change(nodes: &mut [Node], slot: u64, body: AmendmentBody) -> Amendment {
    let previous = nodes[0].runtime().engine().slot_state().previous;
    let a = Amendment {
        chain: chain(),
        slot,
        previous,
        body,
    };
    for n in &mut *nodes {
        assert!(
            n.runtime().engine().eligible(&a),
            "ineligible proposal for slot {slot}"
        );
        n.runtime_mut().unwrap().operator_yes(a.clone()).unwrap();
    }
    nodes[0].runtime_mut().unwrap().propose(a.clone()).unwrap();
    poll_until(nodes, slot, |n| !n.runtime().engine().pending().is_empty());
    a
}

fn ratify(nodes: &mut [Node], slot: u64, body: AmendmentBody, t: u64) -> Amendment {
    let a = propose_change(nodes, slot, body);
    for n in &mut *nodes {
        n.runtime_mut().unwrap().tick(t).unwrap();
    }
    poll_until(nodes, slot, |n| {
        let engine = n.runtime().engine();
        engine.ratified().contains_key(&slot) && engine.is_complete_up_to(t)
    });
    a
}

fn fee(value: u64) -> AmendmentBody {
    AmendmentBody::Setting {
        name: "fee".into(),
        value,
    }
}

fn switch() -> AmendmentBody {
    AmendmentBody::RuleSwitch {
        name: "upgrade".into(),
        enabled: true,
    }
}

// A separate stream allows the test to schedule precisely which signed
// messages have arrived. The runtime still verifies and commits every one.
fn inject(n: &mut CobaltV2BlockNode<'_>, frames: &[Vec<u8>]) {
    let rt = n.runtime_mut().unwrap();
    let received = |rt: &postfiat_node::cobalt_v2_runtime::CobaltV2Node<'_>| {
        rt.traffic().received.values().sum::<u64>()
    };
    // The forwarder has its own identity, independent of every vote signer.
    let mut relay = CobaltV2Transport::bind(
        "127.0.0.1:0".parse().unwrap(),
        TransportConfig::default(),
        chain(),
        signer(RELAY),
        BTreeSet::<ValidatorId>::new(),
    )
    .unwrap();
    let addr = relay.connect(rt.local_addr().unwrap()).unwrap();
    let start = Instant::now();
    while relay.peer_id(addr).is_none() {
        rt.poll().unwrap();
        relay.poll().unwrap();
        assert!(start.elapsed() < WAIT);
    }
    // Confirm the listener before forwarding votes. Wait for the KEY reply
    // so the handshake request cannot count toward the delivery target.
    let confirm = Message {
        chain: chain(),
        sender: id(RELAY),
        slot: 0,
        body: MessageBody::GetKey(id(0)),
    }
    .encode(None)
    .unwrap();
    relay.try_send(addr, &confirm).unwrap();
    while !relay.poll().unwrap().iter().any(|event| event.requested) {
        rt.poll().unwrap();
        assert!(start.elapsed() < WAIT);
    }
    let target = received(rt) + frames.len() as u64;
    for bytes in frames {
        relay.try_send(addr, bytes).unwrap();
    }
    while received(rt) < target {
        relay.poll().unwrap();
        rt.poll().unwrap();
        assert!(start.elapsed() < WAIT);
    }
    drop(relay);
    while rt.peers().any(|(_, peer)| peer == id(RELAY)) {
        rt.poll().unwrap();
        assert!(start.elapsed() < WAIT);
    }
}

fn signed(i: usize, slot: u64, body: MessageBody) -> Vec<u8> {
    Message {
        chain: chain(),
        sender: id(i),
        slot,
        body,
    }
    .encode(Some(signer(i)))
    .unwrap()
}

fn complete_first_time(n: &mut CobaltV2BlockNode<'_>, time: u64) {
    n.runtime_mut().unwrap().advance_time(time).unwrap();
    let checks: Vec<_> = (1..6)
        .map(|i| {
            signed(
                i,
                0,
                MessageBody::Check {
                    time,
                    pairs: vec![],
                },
            )
        })
        .collect();
    inject(n, &checks);
    assert!(n.runtime().engine().is_complete_at_t(time));
}

// Deliver a proof after a quorum of empty CHECKs has already made T complete.
fn late_proof(n: &mut CobaltV2BlockNode<'_>, time: u64, body: AmendmentBody) -> ListedAmendment {
    let amendment = Amendment {
        chain: chain(),
        slot: 1,
        previous: n.state().start.id,
        body,
    };
    let amendment_digest = amendment.digest().unwrap();
    let value = Value {
        amendment_digest,
        time,
    };
    let mut frames = vec![signed(1, 1, MessageBody::Init(amendment.clone()))];
    for vote in [
        MessageBody::Accept {
            amendment_digest,
            time,
        },
        MessageBody::ValueFinish { round: 0, value },
        MessageBody::BinaryFinish {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
    ] {
        frames.extend((1..5).map(|i| signed(i, 1, vote.clone())));
    }
    inject(n, &frames);
    assert_eq!(n.runtime().engine().ratified()[&1], value);
    ListedAmendment {
        time_ms: time,
        amendment,
    }
}

#[test]
fn late_ratification_replaces_pending_in_memory_and_after_restart() {
    let c = setup(false);
    let t = c.start.first_check_t_ms();
    for restart in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut node = create(dir, 0, &c).unwrap();
        complete_first_time(&mut node, t);
        let stale = node.propose_block(1, t + W).unwrap().unwrap();
        assert_eq!(stale.fields.z_ms, t);
        assert!(stale.fields.listed.is_empty());
        let entry = late_proof(&mut node, t, fee(17));
        if restart {
            drop(node);
            node = open(dir, 0, &c).unwrap();
        }
        assert_eq!(
            node.may_vote(&stale),
            VoteOutcome::Refuse(BlockVoteRefusal::ListMismatch)
        );
        let fresh = node.propose_block(1, t + W + 1).unwrap().unwrap();
        assert_eq!(fresh.fields.listed, [entry]);
        assert_eq!(node.may_vote(&fresh), VoteOutcome::Vote);
        assert_eq!(node.propose_block(1, t + W + 2).unwrap().unwrap(), fresh);
        drop(node);
        // A stale file would force a rebuild using a different X.
        let mut node = open(dir, 0, &c).unwrap();
        assert_eq!(node.propose_block(1, t + W + 3).unwrap().unwrap(), fresh);
        node.commit_block(fresh).unwrap();
        assert_eq!(node.state().settings["fee"], 17);
    }
}

#[test]
fn removal_uses_the_same_key_check_for_proposals_votes_and_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let c = setup(false);
    let t = c.start.first_check_t_ms();
    let allowed = std::cell::Cell::new(true);
    let check = |bytes: &[u8; 96]| allowed.get() && check_cobalt_coin_key(bytes);
    let mut node = CobaltV2BlockNode::create_new(
        tmp.path().join("0"),
        config(0, &c),
        c.clone(),
        signer(0),
        &check,
    )
    .unwrap();
    complete_first_time(&mut node, t);
    let key = &c.start.content.coin_keys[0];
    late_proof(
        &mut node,
        t,
        AmendmentBody::RemoveCoinKey {
            dealer: key.dealer,
            key: key.public_key.clone(),
        },
    );
    let block = node.propose_block(1, t + W).unwrap().unwrap();
    assert_eq!(node.may_vote(&block), VoteOutcome::Vote);
    allowed.set(false);
    assert!(matches!(
        node.may_vote(&block),
        VoteOutcome::Refuse(BlockVoteRefusal::InvalidBlock(_))
    ));
    assert_eq!(node.propose_block(1, t + W).unwrap(), Err(BlocksStopped));
    assert!(!tmp.path().join("0/cobalt-v2.blocks/pending").exists());
    assert!(node.commit_block(block.clone()).is_err());
    assert_eq!(node.state().last_height, 0);
    assert_eq!(node.state().coin_keys.len(), 2);
    assert!(node.runtime_mut().is_ok());
    allowed.set(true);
    assert_eq!(node.may_vote(&block), VoteOutcome::Vote);
    node.commit_block(block).unwrap();
    let remaining = BTreeSet::from([c.start.content.coin_keys[1].public_key.clone()]);
    assert_eq!(node.state().coin_keys, remaining);
    drop(node);
    assert_eq!(
        open(tmp.path(), 0, &c).unwrap().state().coin_keys,
        remaining
    );
}

fn lie(n: &mut Node, t: u64) {
    let frame = Message {
        chain: chain(),
        sender: id(5),
        slot: 0,
        body: MessageBody::Check {
            time: t,
            pairs: vec![(100, Digest([9; 48]))],
        },
    }
    .encode(Some(signer(5)))
    .unwrap();
    inject(n, &[frame]);
}

// Relay one stage of the actual signed logs, with no direct engine mutation.
fn relay(nodes: &mut [Node], count: usize, code: u8) {
    let offset = 4 + chain().encode().len();
    let frames: Vec<_> = nodes
        .iter()
        .enumerate()
        .take(count)
        .map(|(i, n)| {
            let bytes = n
                .runtime()
                .engine()
                .stored_messages()
                .iter()
                .rev()
                .find(|bytes| {
                    let header = &bytes[offset..];
                    header[..32] == id(i).0 && header[40] == code
                })
                .unwrap();
            let msg = Message::decode(bytes, Some(&public(i)), &check_cobalt_coin_key).unwrap();
            if code == 4 {
                assert!(matches!(
                    msg.body,
                    MessageBody::Check { time, pairs }
                        if time == NOON + STEP && pairs.len() == 1 && pairs[0].0 == 7
                ));
            } else {
                assert_eq!(msg.slot, 7);
            }
            bytes.clone()
        })
        .collect();
    for (i, n) in nodes.iter_mut().enumerate() {
        let incoming: Vec<_> = frames
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, f)| f.clone())
            .collect();
        inject(n, &incoming);
    }
}

fn propose(nodes: &mut [Node], height: u64, x: u64) -> CobaltBlock {
    let b = nodes[0].propose_block(height, x).unwrap().unwrap();
    for n in nodes {
        assert_eq!(n.may_vote(&b), VoteOutcome::Vote);
    }
    b
}

fn commit(nodes: &mut [Node], b: &CobaltBlock) {
    for n in &mut *nodes {
        n.commit_block(b.clone()).unwrap();
    }
    assert!(nodes.iter().all(|n| n.state() == nodes[0].state()));
}

#[test]
fn offset_needs_recent_checks_from_a_distinct_peer_majority() {
    let dir = tempfile::tempdir().unwrap();
    let c = setup(true);
    let mut n = create(dir.path(), 0, &c).unwrap();
    let t = c.start.first_check_t_ms();
    n.runtime_mut().unwrap().tick(t + 2 * STEP).unwrap();
    let check = |i, time| {
        signed(
            i,
            0,
            MessageBody::Check {
                time,
                pairs: vec![],
            },
        )
    };
    // Neither our own marks, overlapping subsets nor multiple marks from
    // one peer should turn two peers into a majority of five.
    inject(&mut n, &[check(1, t), check(2, t), check(2, t + STEP)]);
    assert_eq!(n.status(t + STEP).unwrap().clock_offset_ms, None);
    inject(&mut n, &[check(3, t + 2 * STEP)]);
    assert_eq!(n.status(t + STEP + 123).unwrap().clock_offset_ms, Some(123));
    assert_eq!(
        n.status(t + 2 * STEP + 120_001).unwrap().clock_offset_ms,
        None
    );
}

#[test]
fn two_slow_clocks_stop_blocks_until_normal_ticks_and_tcp_sync_catch_up() {
    const SKEW: u64 = 20 * 60 * 1_000;
    let dir = tempfile::tempdir().unwrap();
    // Keep the real two-minute CHECK window. A short installation delay
    // exercises both sides of it without flooding TCP with catch-up batches.
    let mut c = setup(false);
    let delay = 4 * STEP;
    c.start.content.d_ms = delay;
    let mut voters: Vec<_> = (0..6).map(|i| create(dir.path(), i, &c).unwrap()).collect();
    connect(&mut voters);
    assert_eq!(voters[0].status(NOON).unwrap().clock_offset_ms, None);

    // All six advance together through two final blocks. CHECKs run W ahead
    // of the latest Z that a fresh proposal can name.
    let covered = c.start.first_check_t_ms() + W + STEP;
    for (height, x) in [(1, covered - STEP), (2, covered)] {
        for n in &mut voters {
            n.runtime_mut().unwrap().tick(x).unwrap();
        }
        poll_until(&mut voters, 1, |n| {
            n.runtime().engine().is_complete_up_to(x)
        });
        for n in &voters {
            let status = n.status(x).unwrap();
            assert!(status.runtime.complete);
            assert_eq!(status.remaining_block_time_ms, i128::from(delay));
            assert_eq!(status.clock_offset_ms, Some(0));
            assert_eq!(n.status(0).unwrap().clock_offset_ms, None);
        }
        let b = propose(&mut voters, height, x);
        assert_eq!(b.fields.z_ms, x - W);
        commit(&mut voters, &b);
    }

    // The last two clocks fall back twenty minutes. They keep ticking and
    // servicing TCP, but cannot sign another CHECK beyond the covered mark.
    let gap = IncompleteMarkStatus {
        time_ms: covered + STEP,
        check_signers: 4,
        blocking_slot: None,
    };
    let deadline = covered + W + delay;
    let real = deadline + STEP;
    for x in [covered + W, deadline - delay / 2, deadline, real] {
        for (i, n) in voters.iter_mut().enumerate() {
            let local = if i < 4 { x } else { x - SKEW };
            n.runtime_mut().unwrap().tick(local).unwrap();
        }
        poll_until(&mut voters, 1, |n| {
            let e = n.runtime().engine();
            if e.first_incomplete_mark() != Some(gap) {
                return false;
            }
            if e.last_own_check_time() == Some(covered) {
                n.status(x - SKEW).unwrap().clock_offset_ms == Some(-(SKEW as i64))
            } else {
                e.check_times_since(x).count() == 4
            }
        });
        for n in &voters[..4] {
            let status = n.status(x).unwrap();
            assert_eq!(status.first_incomplete, Some(gap));
            assert_eq!(
                status.remaining_block_time_ms,
                i128::from(deadline) - i128::from(x)
            );
            assert_eq!(status.clock_offset_ms, Some(0));
        }
        if x <= deadline {
            let height = voters[0].state().last_height + 1;
            let b = propose(&mut voters, height, x);
            assert_eq!(b.fields.z_ms, covered);
            commit(&mut voters, &b);
        }
    }
    for n in &voters[4..] {
        let status = n.status(real - SKEW).unwrap();
        assert_eq!(status.clock_offset_ms, Some(-1_200_000));
        assert_eq!(status.first_incomplete, Some(gap));
        // Future observations must not bypass COB-20.
        assert_eq!(n.runtime().engine().check_times_since(real).count(), 0);
    }
    for n in &mut voters {
        assert_eq!(n.state().last_height, 5);
        assert_eq!(n.state().last_z_ms, covered);
        assert_eq!(n.status(deadline + 1).unwrap().remaining_block_time_ms, -1);
        for x in [deadline + 1, real] {
            assert_eq!(n.propose_block(6, x).unwrap(), Err(BlocksStopped));
            let mut candidate = CobaltBlock {
                height: 6,
                x_ms: x,
                fields: CobaltBlockFields {
                    z_ms: covered,
                    listed: vec![],
                },
            };
            assert_eq!(
                n.may_vote(&candidate),
                VoteOutcome::Refuse(BlockVoteRefusal::InvalidBlock(BlockApplyError::AfterWindow))
            );
            candidate.fields.z_ms = n.state().z_limit_ms(x);
            assert_eq!(
                n.may_vote(&candidate),
                VoteOutcome::Refuse(BlockVoteRefusal::Incomplete {
                    time_ms: gap.time_ms
                })
            );
        }
    }

    // Only correct the two clocks. Normal ticks emit the missed CHECKs
    // and polling retrieves the discarded ones from peers.
    for n in &mut voters[4..] {
        n.runtime_mut().unwrap().tick(real).unwrap();
    }
    poll_until(&mut voters, 1, |n| {
        let e = n.runtime().engine();
        e.last_own_check_time() == Some(real) && e.is_complete_up_to(real)
    });
    for n in &voters {
        let e = n.runtime().engine();
        let owner = e.view_for_slot(1).owner;
        assert_eq!(
            e.check_times_since(gap.time_ms)
                .filter(|&(id, _)| id == owner)
                .count() as u64,
            (real - covered) / STEP
        );
        let status = n.status(real).unwrap();
        assert!(status.runtime.complete);
        assert_eq!(status.first_incomplete.unwrap().time_ms, real + STEP);
        assert_eq!(status.remaining_block_time_ms, i128::from(delay));
        assert_eq!(status.clock_offset_ms, Some(0));
    }
    for (height, x) in [(6, real), (7, real + STEP)] {
        let b = propose(&mut voters, height, x);
        assert_eq!(b.fields.z_ms, x - W);
        commit(&mut voters, &b);
    }
    assert_eq!(voters[0].state().last_height, 7);
}

// Append test mail to the complete v4 snapshot, preserving the validator's
// views, finality, pruned values and winning rounds across the simulated crash.
fn append_frames(dir: &Path, i: usize, frames: Vec<Vec<u8>>) {
    let mut store = CobaltV2DiskStore::open_existing(dir.join(i.to_string())).unwrap();
    let mut snapshot = store.load_existing().unwrap().unwrap();
    snapshot.frames.extend(frames);
    store.commit(&snapshot).unwrap();
}

// Start the worked example at noon with six slots of signed COB-19 proofs.
// The runtime verifies each signer and reconstructs the prefix on open.
fn noon_prefix(dir: &Path, c: &BlockNodeConfig) -> Vec<Node> {
    let mut prefix = Vec::new();
    let mut previous = c.start.id;
    for slot in 1..=6 {
        let a = Amendment {
            chain: chain(),
            slot,
            previous,
            body: fee(slot),
        };
        let time = c.start.x_ms + slot * STEP;
        let amendment_digest = a.digest().unwrap();
        let value = Value {
            amendment_digest,
            time,
        };
        prefix.push(signed(0, slot, MessageBody::Init(a)));
        for i in 0..6 {
            prefix.push(signed(
                i,
                0,
                MessageBody::Check {
                    time,
                    pairs: vec![(slot, amendment_digest)],
                },
            ));
            for body in [
                MessageBody::Accept {
                    amendment_digest,
                    time,
                },
                MessageBody::BinaryFinish {
                    cob10_round: 0,
                    round: 0,
                    bit: true,
                },
                MessageBody::ValueFinish { round: 0, value },
            ] {
                prefix.push(signed(i, slot, body));
            }
        }
        previous = amendment_digest;
    }
    for i in 0..6 {
        drop(create(dir, i, c).unwrap());
        append_frames(dir, i, prefix.clone());
    }
    let voters = nodes(dir, c);
    for n in &voters {
        assert_eq!(n.runtime().engine().slot_state().previous, previous);
        assert!(n.runtime().engine().is_complete_up_to(NOON));
    }
    voters
}

// Batch the skipped, signed CHECKs at the crash boundary. Reopening verifies
// them with the recipient's own view, just as for the earlier proof prefix.
fn skipped_checks(dir: &Path, mut voters: Vec<Node>, c: &BlockNodeConfig) -> Vec<Node> {
    let mut batches = Vec::new();
    for n in &mut voters {
        let rt = n.runtime_mut().unwrap();
        let first = rt.engine().stored_messages().len();
        let target = NOON + 1_200_000;
        rt.tick(target).unwrap();
        assert_eq!(
            rt.engine().stored_messages().len() - first,
            MAX_CHECKS_PER_BATCH
        );
        rt.poll().unwrap();
        assert_eq!(rt.engine().last_own_check_time(), Some(target));
        let offset = 4 + chain().encode().len();
        let owner = rt.engine().view_for_slot(1).owner;
        let batch: Vec<_> = rt.engine().stored_messages()[first..]
            .iter()
            .filter(|f| f[offset..offset + 32] == owner.0 && f[offset + 40] == 4)
            .cloned()
            .collect();
        assert_eq!(batch.len(), 79);
        batches.push(batch);
    }
    drop(voters);
    for i in 0..6 {
        let frames = batches
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .flat_map(|(_, batch)| batch.iter().cloned())
            .collect();
        append_frames(dir, i, frames);
    }
    nodes(dir, c)
}

#[test]
fn blocks_wait_for_cobalt_across_tcp_loss_and_disk_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let c = setup(false);
    let mut voters = noon_prefix(dir, &c);
    connect(&mut voters);
    let a = propose_change(&mut voters, 7, switch());
    let t = NOON + STEP;
    for n in &mut voters {
        n.runtime_mut().unwrap().tick(t).unwrap();
    }
    // Crash after CHECK persistence, before the peers can poll their queues.
    drop(voters);
    let mut voters = nodes(dir, &c);
    relay(&mut voters, 6, 4);
    relay(&mut voters, 6, 5);
    // v6 signs a contradictory CHECK, which cannot count a second time.
    lie(&mut voters[0], t);
    // From 12:00:16 the ELECTs of v5 and v6 are lost.
    relay(&mut voters, 4, 7);
    for n in &voters {
        let e = n.runtime().engine();
        assert!(e.is_valid(
            7,
            Value {
                amendment_digest: a.digest().unwrap(),
                time: t
            }
        ));
        assert_eq!(e.lowest_unratified_slot(), 7);
        assert_eq!(e.first_incomplete_time(), Some(t));
    }
    let mut chain = vec![];
    for x in [NOON + W, NOON + W + STEP, NOON + W + D] {
        let b = propose(&mut voters, chain.len() as u64 + 1, x);
        assert_eq!(b.fields.z_ms, NOON);
        assert!(x < t + W + D);
        commit(&mut voters, &b);
        assert!(!voters[0].state().rule_switches["upgrade"]);
        chain.push(b);
    }
    let stopped = NOON + W + D + 1000;
    for n in &mut voters {
        assert_eq!(n.propose_block(4, stopped).unwrap(), Err(BlocksStopped));
    }
    drop(voters);
    let mut voters = nodes(dir, &c);
    for n in &mut voters {
        assert_eq!(n.state().last_z_ms, NOON);
        assert_eq!(n.state().listed().len(), 6);
        assert!(n.runtime().engine().slot_proof(6).is_some());
        assert_eq!(
            n.runtime().engine().stored_state().pruned_checks_through,
            Some(NOON)
        );
    }
    // 12:20:00. GET-MESSAGES recovers the missed ELECTs over TCP.
    connect(&mut voters);
    poll_until(&mut voters, 7, |n| {
        n.runtime().engine().is_complete_up_to(t)
    });
    let mut voters = skipped_checks(dir, voters, &c);
    assert!(voters
        .iter()
        .all(|n| n.runtime().engine().is_complete_up_to(NOON + 1_200_000)));
    let b = propose(&mut voters, 4, NOON + 1_205_000);
    assert_eq!(b.fields.z_ms, NOON + 1_080_000);
    assert_eq!(
        b.fields.listed,
        [ListedAmendment {
            time_ms: t,
            amendment: a
        }]
    );
    assert_eq!(t + W + D, NOON + 1_035_000);
    commit(&mut voters, &b);
    chain.push(b);
    let live = voters[0].state().clone();
    assert!(live.rule_switches["upgrade"]);
    assert_eq!(
        live,
        replay_from_start(
            c.start.clone(),
            c.initial_rules.clone(),
            c.initial_settings.clone(),
            &chain
        )
        .unwrap()
    );
    drop(voters);
    let n = open(dir, 0, &c).unwrap();
    assert_eq!(n.state(), &live);
    let snapshot = n.runtime().engine().stored_state();
    assert_eq!(snapshot.final_block_z, Some(NOON + 1_080_000));
    assert_eq!(snapshot.listed_amendments.len(), 7);
    assert_eq!(snapshot.pruned_slots.len(), 7);
    for (&slot, &value) in &snapshot.listed_amendments {
        assert_eq!(snapshot.pruned_slots[&slot], (value, 0));
    }
    assert!(n.runtime().engine().value_run(7).is_none());
    for (&slot, entry) in live.listed() {
        assert_eq!(
            snapshot.listed_amendments[&slot],
            Value {
                amendment_digest: entry.amendment.digest().unwrap(),
                time: entry.time_ms,
            }
        );
    }
    assert_eq!(snapshot.pruned_checks_through, snapshot.final_block_z);
    assert!(n.runtime().engine().slot_proof(7).is_some());
}

#[test]
fn differing_views_activation_reproposal_and_replay_at_every_height() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let c = setup(true);
    let mut old = c.clone();
    old.capabilities = ProgramCapabilities::default();
    let mut voters: Vec<_> = (0..6).map(|i| create(dir, i, &c).unwrap()).collect();
    connect(&mut voters);
    let t = c.start.first_check_t_ms();
    ratify(&mut voters, 1, switch(), t);
    let original = propose(&mut voters, 1, t + W);
    ratify(&mut voters, 2, fee(17), t + STEP);
    let changed = id(4);
    ratify(
        &mut voters,
        3,
        AmendmentBody::Validator {
            id: changed,
            action: ValidatorAction::Replace {
                block_key: Box::new(public(REPLACEMENT)),
                bridge_key: [0x99; 64],
            },
        },
        t + 2 * STEP,
    );
    let key = &c.start.content.coin_keys[0];
    ratify(
        &mut voters,
        4,
        AmendmentBody::RemoveCoinKey {
            dealer: key.dealer,
            key: key.public_key.clone(),
        },
        t + 3 * STEP,
    );
    drop(voters);
    let mut voters = nodes(dir, &c);
    lie(&mut voters[0], t);
    let later = t + W + 3 * STEP;
    assert_eq!(propose(&mut voters, 1, later), original);
    let competing = voters[1].propose_block(1, later).unwrap().unwrap();
    assert_eq!(competing.fields.listed.len(), 4);
    assert_eq!(original.fields.listed.len(), 1);
    for n in &voters {
        assert_eq!(n.may_vote(&competing), VoteOutcome::Vote);
    }
    let mut history = vec![voters[0].state().clone()];
    let mut blocks = vec![original.clone()];
    commit(&mut voters, &original);
    history.push(voters[0].state().clone());
    drop(voters);
    let due = t + W + D;
    for (h, x) in [(2, later), (3, due - 1), (4, due), (5, due + 1)] {
        let mut voters = nodes(dir, &c);
        let b = propose(&mut voters, h, x);
        let upgraded = voters.pop().unwrap();
        drop(upgraded);
        let mut older = open(dir, 5, &old).unwrap();
        if x < due {
            assert_eq!(older.may_vote(&b), VoteOutcome::Vote);
        } else {
            assert!(
                matches!(older.may_vote(&b),VoteOutcome::AbstainUnknownChange(r) if r.len()==2)
            );
        }
        let effects = older.commit_block(b.clone()).unwrap();
        commit(&mut voters, &b);
        assert_eq!(voters[0].state(), older.state());
        let s = older.state();
        assert_eq!(
            s.validators[&changed],
            postfiat_consensus_cobalt::v2::wire::ValidatorKeys::new(
                public(REPLACEMENT),
                [0x99; 64]
            )
        );
        assert_eq!(s.validators.len(), 6);
        assert_eq!(
            s.coin_keys,
            [c.start.content.coin_keys[1].public_key.clone()].into()
        );
        assert_eq!(s.rule_switches["upgrade"], x >= due);
        assert_eq!(s.settings["fee"], if x < due { 0 } else { 17 });
        assert_eq!(s.waiting.len(), if x < due { 2 } else { 0 });
        assert_eq!(effects.validator_changes_at_end.len(), usize::from(h == 2));
        assert_eq!(effects.settings_at_start.len(), usize::from(h == 4));
        assert_eq!(effects.rule_switches_at_start.len(), usize::from(h == 4));
        blocks.push(b);
        history.push(s.clone());
    }
    assert_eq!(
        replay_history(c.start, c.initial_rules, c.initial_settings, &blocks).unwrap(),
        history
    );
}

#[test]
fn restart_repairs_missing_finality_but_rejects_conflicting_slot_digest_or_time() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let root = dir.join("0");
    let c = setup(false);
    let mut node = create(dir, 0, &c).unwrap();
    let t = c.start.first_check_t_ms();
    let amendment = Amendment {
        chain: chain(),
        slot: 1,
        previous: c.start.id,
        body: fee(17),
    };
    let digest = amendment.digest().unwrap().0;
    let block = CobaltBlock {
        height: 1,
        x_ms: t + STEP + W,
        fields: CobaltBlockFields {
            z_ms: t + STEP,
            listed: vec![ListedAmendment {
                time_ms: t,
                amendment,
            }],
        },
    };
    // The block reaches disk before the slot snapshot. The node may still
    // be waiting for the corresponding local ratification proof on restart.
    fs::write(root.join("cobalt-v2.snapshot.tmp"), b"interrupted").unwrap();
    assert!(node.commit_block(block).is_err());
    drop(node);
    let node = open(dir, 0, &c).unwrap();
    assert_eq!(
        node.runtime().engine().stored_state().listed_amendments[&1],
        Value {
            amendment_digest: Digest(digest),
            time: t
        }
    );
    drop(node);

    let original = CobaltV2DiskStore::open_existing(&root)
        .unwrap()
        .load_existing()
        .unwrap()
        .unwrap();
    let mut wrong_digest = digest;
    wrong_digest[0] ^= 1;
    for (slot, d, time) in [(2, digest, t), (1, wrong_digest, t), (1, digest, t + STEP)] {
        let mut bad = original.clone();
        bad.listed_amendments = BTreeMap::from([(slot, (d, time))]);
        CobaltV2DiskStore::open_existing(&root)
            .unwrap()
            .commit(&bad)
            .unwrap();
        assert!(matches!(open(dir, 0, &c), Err(e) if e.kind() == std::io::ErrorKind::InvalidData));
    }
}

#[test]
fn restart_rejects_deleted_final_block_even_when_z_and_list_are_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let c = setup(false);
    let mut node = create(dir, 0, &c).unwrap();
    let z_ms = c.start.first_check_t_ms();
    for height in 1..=2 {
        node.commit_block(CobaltBlock {
            height,
            x_ms: z_ms + W + height,
            fields: CobaltBlockFields {
                z_ms,
                listed: vec![],
            },
        })
        .unwrap();
    }
    drop(node);
    assert_eq!(open(dir, 0, &c).unwrap().state().last_height, 2);
    fs::remove_file(dir.join("0/cobalt-v2.blocks/00000000000000000002.block")).unwrap();
    assert!(matches!(open(dir, 0, &c), Err(e) if e.kind() == std::io::ErrorKind::InvalidData));
}

#[test]
fn restart_verifies_the_tip_hash_and_requires_intact_metadata() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let store = dir.join("0/cobalt-v2.blocks");
    let c = setup(false);
    let mut node = create(dir, 0, &c).unwrap();
    let z_ms = c.start.first_check_t_ms();
    let x_ms = z_ms + W;
    node.commit_block(CobaltBlock {
        height: 1,
        x_ms,
        fields: CobaltBlockFields {
            z_ms,
            listed: vec![],
        },
    })
    .unwrap();
    drop(node);

    // Same height, X and Z, with a different valid list and file checksum.
    let path = store.join("00000000000000000001.block");
    let original = fs::read(&path).unwrap();
    let other = CobaltBlockFields {
        z_ms,
        listed: vec![ListedAmendment {
            time_ms: z_ms,
            amendment: Amendment {
                chain: chain(),
                slot: 1,
                previous: c.start.id,
                body: fee(17),
            },
        }],
    };
    let mut bytes = original[..16].to_vec();
    bytes.extend(other.encode().unwrap());
    bytes.extend(sha3_256_bytes(&bytes));
    fs::write(&path, bytes).unwrap();
    assert!(matches!(open(dir, 0, &c), Err(e) if e.kind() == std::io::ErrorKind::InvalidData));
    fs::write(&path, original).unwrap();
    assert_eq!(open(dir, 0, &c).unwrap().state().last_height, 1);

    let tip = store.join("tip");
    let mut bytes = fs::read(&tip).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&tip, bytes).unwrap();
    assert!(matches!(open(dir, 0, &c), Err(e) if e.kind() == std::io::ErrorKind::InvalidData));
    fs::remove_file(tip).unwrap();
    assert!(open(dir, 0, &c).is_err());
}

#[test]
fn restart_finishes_a_durable_finalization_on_either_side_of_the_tip_rename() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let store = dir.join("0/cobalt-v2.blocks");
    let tip = store.join("tip");
    let staged = store.join("finalizing");
    let c = setup(false);
    let mut node = create(dir, 0, &c).unwrap();
    let z_ms = c.start.first_check_t_ms();
    for height in 1..=2 {
        let previous = fs::read(&tip).unwrap();
        node.commit_block(CobaltBlock {
            height,
            x_ms: z_ms + W + height,
            fields: CobaltBlockFields {
                z_ms,
                listed: vec![],
            },
        })
        .unwrap();
        drop(node);
        let expected = fs::read(&tip).unwrap();
        let file = store.join(format!("{height:020}.block"));
        fs::rename(&file, &staged).unwrap();
        if height == 1 {
            fs::write(&tip, previous).unwrap();
        }
        node = open(dir, 0, &c).unwrap();
        assert_eq!(node.state().last_height, height);
        assert_eq!(fs::read(&tip).unwrap(), expected);
        assert!(file.exists() && !staged.exists());
    }
    drop(node);
    fs::remove_file(store.join("00000000000000000001.block")).unwrap();
    assert!(matches!(open(dir, 0, &c), Err(e) if e.kind() == std::io::ErrorKind::InvalidData));
}

#[test]
fn durable_block_repairs_interrupted_finality_and_skips_covered_checks() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let root = dir.join("0");
    let c = setup(false);
    let mut n = create(dir, 0, &c).unwrap();
    let t = c.start.first_check_t_ms();
    let b = CobaltBlock {
        height: 1,
        x_ms: t + W,
        fields: CobaltBlockFields {
            z_ms: t,
            listed: vec![],
        },
    };
    assert!(matches!(
        n.may_vote(&b),
        VoteOutcome::Refuse(BlockVoteRefusal::Incomplete { .. })
    ));
    // Fail the slots write after the block's directory fsync.
    fs::write(root.join("cobalt-v2.snapshot.tmp"), b"interrupted").unwrap();
    let failure = n.commit_block(b.clone()).unwrap_err();
    assert!(failure.to_string().contains("reload required"));
    assert_eq!(
        n.may_vote(&b),
        VoteOutcome::Refuse(BlockVoteRefusal::ReloadRequired)
    );
    assert!(n.runtime_mut().is_err());
    drop(n);
    let store = CobaltV2DiskStore::open_existing(&root).unwrap();
    assert_eq!(
        store.load_existing().unwrap().unwrap().final_block_z,
        Some(c.start.z_ms)
    );
    drop(store);
    let blocks = root.join("cobalt-v2.blocks");
    fs::write(blocks.join("write.tmp"), b"never promote me").unwrap();
    let mut n = open(dir, 0, &c).unwrap();
    assert_eq!(n.state().last_height, 1);
    assert_eq!(n.state().last_z_ms, t);
    assert!(!blocks.join("write.tmp").exists());
    n.runtime_mut().unwrap().tick(t).unwrap();
    assert_eq!(n.runtime().engine().last_check_t(), None);
    n.runtime_mut().unwrap().tick(t + STEP).unwrap();
    assert_eq!(n.runtime().engine().last_check_t(), Some(t + STEP));
    assert!(n.commit_block(b).is_err());
    assert!(n.runtime_mut().is_ok());
    drop(n);
    let mut wrong = c.clone();
    wrong.start.id.0[0] ^= 1;
    assert!(open(dir, 0, &wrong).is_err());
    let file = blocks.join("00000000000000000001.block");
    let mut data = fs::read(&file).unwrap();
    data[12] ^= 1;
    fs::write(file, data).unwrap();
    assert!(open(dir, 0, &c).is_err());
}

#[test]
fn coin_book_must_match_the_start_commitments_on_create_and_restart() {
    use postfiat_consensus_cobalt::v2::coin::{CoinKeySpec, CoinSubsetSpec, LocalCoinSecrets};
    use postfiat_node::{cobalt_v2_coin_store::CoinSecretStore, cobalt_v2_runtime::CoinNodeConfig};

    let dir = tempfile::tempdir().unwrap();
    let c = setup(false);
    let start = |fresh: bool, mismatch: bool| {
        let mut cfg = config(0, &c);
        let mut specs: Vec<_> = c
            .start
            .content
            .coin_keys
            .iter()
            .map(|key| CoinKeySpec {
                dealer: key.dealer,
                public_key: key.public_key.clone(),
                subsets: key
                    .subsets
                    .iter()
                    .map(|s| {
                        (
                            s.subset.digest(&chain()),
                            CoinSubsetSpec {
                                subset: s.subset.clone(),
                                commitment: s.commitment.clone(),
                            },
                        )
                    })
                    .collect(),
            })
            .collect();
        if mismatch {
            let other = specs[1].public_key.clone();
            specs[0].subsets.values_mut().next().unwrap().commitment[1] = other;
        }
        cfg.coin = Some(CoinNodeConfig {
            specs,
            store: CoinSecretStore::new(dir.path()),
        });
        if fresh {
            Node::create_new(
                dir.path(),
                cfg,
                c.clone(),
                signer(0),
                &check_cobalt_coin_key,
            )
        } else {
            Node::open_existing(
                dir.path(),
                cfg,
                c.clone(),
                signer(0),
                &check_cobalt_coin_key,
            )
        }
    };
    CoinSecretStore::new(dir.path())
        .save(&LocalCoinSecrets::default())
        .unwrap();
    assert!(start(false, false).is_err());
    assert!(start(true, true).is_err());
    drop(start(true, false).unwrap());
    assert!(start(true, false).is_err());
    assert!(start(false, true).is_err());
    drop(start(false, false).unwrap());
    let snapshot = dir.path().join("cobalt-v2.snapshot");
    fs::remove_file(&snapshot).unwrap();
    assert!(start(false, false).is_err());
    assert!(start(true, false).is_err());
    assert!(!snapshot.exists());
}

#[test]
fn discard_preparation_and_reopen_enforce_store_bounds_and_refusals() {
    let c = setup(false);

    // Unexpected file inside cobalt-v2.blocks prevents fresh creation cleanup.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("0");
    let blocks = root.join("cobalt-v2.blocks");
    fs::create_dir_all(&blocks).unwrap();
    fs::write(blocks.join("00000000000000000001.block"), b"final").unwrap();
    assert!(create(tmp.path(), 0, &c).is_err());

    // Corrupt tip checksum inside cobalt-v2.blocks prevents fresh creation cleanup.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("0");
    let blocks = root.join("cobalt-v2.blocks");
    fs::create_dir_all(&blocks).unwrap();
    fs::write(blocks.join("tip"), vec![0u8; 88]).unwrap();
    assert!(create(tmp.path(), 0, &c).is_err());

    // Non-zero height tip (even with valid checksum) prevents fresh creation cleanup.
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("0");
    let blocks = root.join("cobalt-v2.blocks");
    fs::create_dir_all(&blocks).unwrap();
    let mut tip = 1u64.to_be_bytes().to_vec();
    tip.extend([0u8; 48]);
    tip.extend(sha3_256_bytes(&tip));
    fs::write(blocks.join("tip"), tip).unwrap();
    assert!(create(tmp.path(), 0, &c).is_err());

    // Symlink in place of cobalt-v2.blocks prevents fresh creation cleanup.
    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("0");
        let target = tmp.path().join("target");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&target).unwrap();
        std::os::unix::fs::symlink(&target, root.join("cobalt-v2.blocks")).unwrap();
        assert!(create(tmp.path(), 0, &c).is_err());
    }

    // Oversized start file is rejected specifically by size (Error::Length),
    // distinct from a 32-byte anchor mismatch (Error::InvalidGenesis).
    let tmp = tempfile::tempdir().unwrap();
    drop(create(tmp.path(), 0, &c).unwrap());
    let start_path = tmp.path().join("0/cobalt-v2.blocks/start");
    let valid_anchor = fs::read(&start_path).unwrap();
    assert_eq!(valid_anchor.len(), 32);

    let mut wrong_anchor = valid_anchor.clone();
    wrong_anchor[0] ^= 1;
    fs::write(&start_path, &wrong_anchor).unwrap();
    let err = open(tmp.path(), 0, &c).err().expect("mismatched anchor");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        err.get_ref()
            .and_then(|e| e.downcast_ref::<postfiat_consensus_cobalt::v2::wire::Error>()),
        Some(&postfiat_consensus_cobalt::v2::wire::Error::InvalidGenesis)
    );

    let mut oversized_anchor = valid_anchor.clone();
    oversized_anchor.push(0);
    fs::write(&start_path, &oversized_anchor).unwrap();
    let err = open(tmp.path(), 0, &c).err().expect("oversized start file");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        err.get_ref()
            .and_then(|e| e.downcast_ref::<postfiat_consensus_cobalt::v2::wire::Error>()),
        Some(&postfiat_consensus_cobalt::v2::wire::Error::Length)
    );
}

#[test]
fn start_refusals_chained_tip_pending_cleanup_and_snapshot_preservation() {
    let c = setup(false);

    // CobaltV2BlockNode::start refusals: wrong z_ms, wrong view chain, wrong genesis,
    // rejected coin commitment key, mismatched initial view.
    let tmp = tempfile::tempdir().unwrap();
    let mut bad_z = c.clone();
    bad_z.start.z_ms += STEP;
    assert!(create(tmp.path(), 0, &bad_z).is_err());

    let mut bad_chain_cfg = config(0, &c);
    bad_chain_cfg.view.chain.protocol_version += 1;
    assert!(Node::create_new(
        tmp.path().join("bad-chain"),
        bad_chain_cfg,
        c.clone(),
        signer(0),
        &check_cobalt_coin_key,
    )
    .is_err());

    let mut bad_genesis_cfg = config(0, &c);
    bad_genesis_cfg.genesis.first_time += STEP;
    assert!(Node::create_new(
        tmp.path().join("bad-genesis"),
        bad_genesis_cfg,
        c.clone(),
        signer(0),
        &check_cobalt_coin_key,
    )
    .is_err());

    assert!(Node::create_new(
        tmp.path().join("bad-coin-check"),
        config(0, &c),
        c.clone(),
        signer(0),
        &|_| false,
    )
    .is_err());

    let mut bad_view_cfg = config(0, &c);
    bad_view_cfg.view = TrustView::new(
        chain(),
        id(0),
        1,
        1,
        vec![EssentialSubset::new(vec![id(0)], 0, 1).unwrap()],
    )
    .unwrap();
    assert!(Node::create_new(
        tmp.path().join("bad-view"),
        bad_view_cfg,
        c.clone(),
        signer(0),
        &check_cobalt_coin_key,
    )
    .is_err());

    // Commit two blocks, verify pending is removed on commit, chained tip catches
    // tampering with block 1 even with a recomputed block-1 checksum, and a bad
    // block store fails BEFORE rewriting the runtime snapshot.
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut node = create(dir, 0, &c).unwrap();
    let t = c.start.first_check_t_ms();
    let store = dir.join("0/cobalt-v2.blocks");
    let b1 = CobaltBlock {
        height: 1,
        x_ms: t + W,
        fields: CobaltBlockFields {
            z_ms: t - STEP,
            listed: vec![],
        },
    };
    let proposed = node.propose_block(1, t + W).unwrap().unwrap();
    assert_eq!(proposed, b1);
    assert!(store.join("pending").exists());
    node.commit_block(b1.clone()).unwrap();
    assert!(
        !store.join("pending").exists(),
        "pending file must be removed once its block is committed"
    );

    let b2 = CobaltBlock {
        height: 2,
        x_ms: t + W + STEP,
        fields: CobaltBlockFields {
            z_ms: t - STEP,
            listed: vec![],
        },
    };
    node.commit_block(b2).unwrap();
    drop(node);

    // A pending file with height > last_height + 1 is rejected on reopen.
    let bad_pending = CobaltBlock {
        height: 4,
        x_ms: t + W + 2 * STEP,
        fields: CobaltBlockFields {
            z_ms: t - STEP,
            listed: vec![],
        },
    };
    let mut pbytes = bad_pending.height.to_be_bytes().to_vec();
    pbytes.extend(bad_pending.x_ms.to_be_bytes());
    pbytes.extend(bad_pending.fields.encode().unwrap());
    pbytes.extend(sha3_256_bytes(&pbytes));
    fs::write(store.join("pending"), &pbytes).unwrap();
    assert!(open(dir, 0, &c).is_err());
    fs::remove_file(store.join("pending")).unwrap();

    // Tamper with block 1's x_ms (keeping height 2 and tip untouched and
    // recomputing block 1's own checksum validly). Chained tip MUST reject it,
    // and cobalt-v2.snapshot must NOT be rewritten even with a new initial_now_ms.
    let snap_path = dir.join("0/cobalt-v2.snapshot");
    let snap_before = fs::read(&snap_path).unwrap();
    let block1_path = store.join("00000000000000000001.block");
    let block1_orig = fs::read(&block1_path).unwrap();
    let mut b1_tampered = b1.clone();
    b1_tampered.x_ms += 1;
    let mut tbytes = b1_tampered.height.to_be_bytes().to_vec();
    tbytes.extend(b1_tampered.x_ms.to_be_bytes());
    tbytes.extend(b1_tampered.fields.encode().unwrap());
    tbytes.extend(sha3_256_bytes(&tbytes));
    fs::write(&block1_path, &tbytes).unwrap();

    let mut reopen_cfg = config(0, &c);
    reopen_cfg.initial_now_ms = Some(t + 4 * STEP);
    reopen_cfg.known_keys.push(public(REPLACEMENT));
    assert!(Node::open_existing(
        dir.join("0"),
        reopen_cfg,
        c.clone(),
        signer(0),
        &check_cobalt_coin_key,
    )
    .is_err());
    assert_eq!(
        fs::read(&snap_path).unwrap(),
        snap_before,
        "failed block-store verification must not rewrite cobalt-v2.snapshot"
    );

    // Restore block 1 and verify reopen succeeds cleanly.
    fs::write(&block1_path, &block1_orig).unwrap();
    assert_eq!(open(dir, 0, &c).unwrap().state().last_height, 2);
}

#[test]
fn review_964_r3_point1_two_pq_changes_in_one_or_two_blocks_vote_next_ten_across_restart() {
    use postfiat_consensus_cobalt::v2::{
        binary::BinaryMessage,
        slots::{PQ_MAX_PROOFS_SETTING, PQ_MAX_VERIFY_UNITS_SETTING},
    };
    use postfiat_types::pq_proof_quota::PqBlockQuota;

    let base = setup(false);
    let catalog =
        RuleCatalog::built_in_from_pq_quota(PqBlockQuota::new(4, 4_080).unwrap()).unwrap();
    let cfg_blocks = BlockNodeConfig {
        start: base.start,
        initial_rules: catalog.switches.clone(),
        initial_settings: catalog.initial_settings(),
        capabilities: ProgramCapabilities::built_in(),
    };
    let make_node_cfg = |i: usize| {
        let view = cfg_blocks
            .start
            .content
            .validators
            .iter()
            .find(|v| v.validator_id() == id(i))
            .unwrap()
            .first_view
            .view();
        let mut cfg = NodeConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            view.clone(),
            cfg_blocks.start.genesis(catalog.clone()),
        );
        cfg.known_keys = (0..6).map(public).collect();
        cfg
    };

    let tmp = tempfile::tempdir().unwrap();
    let dir_one = tmp.path().join("one_block");
    let dir_two = tmp.path().join("two_blocks");
    let mut node_one = Node::create_new(
        &dir_one,
        make_node_cfg(0),
        cfg_blocks.clone(),
        signer(0),
        &check_cobalt_coin_key,
    )
    .unwrap();
    let mut node_two = Node::create_new(
        &dir_two,
        make_node_cfg(0),
        cfg_blocks.clone(),
        signer(0),
        &check_cobalt_coin_key,
    )
    .unwrap();

    let t1 = cfg_blocks.start.first_check_t_ms();
    let t2 = t1 + STEP;
    let p1 = Amendment {
        chain: chain(),
        slot: 1,
        previous: cfg_blocks.start.id,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    };
    let p2 = Amendment {
        chain: chain(),
        slot: 2,
        previous: p1.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    };
    let feed_ratification = |node: &mut Node, a: &Amendment, t: u64| {
        let v = Value {
            amendment_digest: a.digest().unwrap(),
            time: t,
        };
        // Ratified by validators 1..=5 without validator 0 supporting it.
        let mut frames = vec![signed(1, a.slot, MessageBody::Init(a.clone()))];
        for body in [
            MessageBody::ValueFinish { round: 1, value: v },
            BinaryMessage::Finish { bit: true }.into_body(1),
            BinaryMessage::Finish { bit: false }.into_body(0),
            MessageBody::Accept {
                amendment_digest: v.amendment_digest,
                time: v.time,
            },
        ] {
            for i in 1..=5 {
                frames.push(signed(i, a.slot, body.clone()));
            }
        }
        inject(node, &frames);
    };
    let feed_checks = |node: &mut Node, t: u64| {
        node.runtime_mut().unwrap().tick(t).unwrap();
        let frames: Vec<Vec<u8>> = (1..6)
            .map(|i| {
                signed(
                    i,
                    0,
                    MessageBody::Check {
                        time: t,
                        pairs: Vec::new(),
                    },
                )
            })
            .collect();
        inject(node, &frames);
    };

    for n in [&mut node_one, &mut node_two] {
        feed_ratification(n, &p1, t1);
        feed_ratification(n, &p2, t2);
        feed_checks(n, t1);
        feed_checks(n, t2);
    }

    // Node 1 commits both changes in ONE block; Node 2 commits them in TWO blocks.
    let b_one = CobaltBlock {
        height: 1,
        x_ms: t2 + W,
        fields: CobaltBlockFields {
            z_ms: t2,
            listed: vec![
                ListedAmendment {
                    time_ms: t1,
                    amendment: p1.clone(),
                },
                ListedAmendment {
                    time_ms: t2,
                    amendment: p2.clone(),
                },
            ],
        },
    };
    assert_eq!(node_one.may_vote(&b_one), VoteOutcome::Vote);
    node_one.commit_block(b_one).unwrap();

    let b_two_1 = CobaltBlock {
        height: 1,
        x_ms: t1 + W,
        fields: CobaltBlockFields {
            z_ms: t1,
            listed: vec![ListedAmendment {
                time_ms: t1,
                amendment: p1,
            }],
        },
    };
    assert_eq!(node_two.may_vote(&b_two_1), VoteOutcome::Vote);
    node_two.commit_block(b_two_1).unwrap();

    let b_two_2 = CobaltBlock {
        height: 2,
        x_ms: t2 + W,
        fields: CobaltBlockFields {
            z_ms: t2,
            listed: vec![ListedAmendment {
                time_ms: t2,
                amendment: p2,
            }],
        },
    };
    assert_eq!(node_two.may_vote(&b_two_2), VoteOutcome::Vote);
    node_two.commit_block(b_two_2).unwrap();

    assert_eq!(node_one.state().settings[PQ_MAX_PROOFS_SETTING], 16);
    assert_eq!(
        node_one.state().settings[PQ_MAX_VERIFY_UNITS_SETTING],
        4_080
    );
    assert_eq!(node_one.state().settings, node_two.state().settings);

    // Vote on the next 10 blocks, reopening both nodes from disk after block 5.
    for step in 1..=10u64 {
        let z = t2 + step * STEP;
        let x = z + W;
        feed_checks(&mut node_one, z);
        feed_checks(&mut node_two, z);
        let next_one = CobaltBlock {
            height: 1 + step,
            x_ms: x,
            fields: CobaltBlockFields {
                z_ms: z,
                listed: vec![],
            },
        };
        let next_two = CobaltBlock {
            height: 2 + step,
            x_ms: x,
            fields: CobaltBlockFields {
                z_ms: z,
                listed: vec![],
            },
        };
        assert_eq!(
            node_one.may_vote(&next_one),
            VoteOutcome::Vote,
            "one-block node must vote on block {step}/10"
        );
        assert_eq!(
            node_two.may_vote(&next_two),
            VoteOutcome::Vote,
            "two-block node must vote on block {step}/10"
        );
        node_one.commit_block(next_one).unwrap();
        node_two.commit_block(next_two).unwrap();

        if step == 5 {
            drop(node_one);
            drop(node_two);
            node_one = Node::open_existing(
                &dir_one,
                make_node_cfg(0),
                cfg_blocks.clone(),
                signer(0),
                &check_cobalt_coin_key,
            )
            .unwrap();
            node_two = Node::open_existing(
                &dir_two,
                make_node_cfg(0),
                cfg_blocks.clone(),
                signer(0),
                &check_cobalt_coin_key,
            )
            .unwrap();
            assert_eq!(node_one.state().settings, node_two.state().settings);
            assert_eq!(node_one.state().settings[PQ_MAX_PROOFS_SETTING], 16);
        }
    }
}
