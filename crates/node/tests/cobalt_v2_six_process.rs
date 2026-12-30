//! The parent supplies only local commands. All agreement, recovery and
//! directory traffic between validators crosses real loopback TCP streams.
use postfiat_consensus_cobalt::v2::{
    slots::{GenesisConfig, RuleCatalog, SettingRule, StoredState, CHECK_INTERVAL_MS as STEP},
    view::{SharedSubsetImpact, ViewLinkImpact, ViewStatus},
    wire::{
        Amendment, AmendmentBody, Chain, CoinKey, Digest, EssentialSubset, Message, MessageBody,
        PublicKey, TrustView, ValidatorId, Value,
    },
};
use postfiat_crypto_provider::{signature, SignatureKeyPair, SignatureScheme::MlDsa87};
use postfiat_network::cobalt_v2::{CobaltV2Transport, SingleTarget, TransportConfig};
use postfiat_node::cobalt_v2_runtime::{
    decode_snapshot, CobaltV2Node, Control, NodeConfig, Status,
};
use postfiat_storage::cobalt_v2_store::CobaltV2DiskStore;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

const START: Digest = Digest([7; 48]);
const WORKER: &str = "COBALT_V2_CHILD_CONFIG";
const WAIT: Duration = Duration::from_secs(60);
const LIAR: usize = 5;

fn key(i: usize) -> SignatureKeyPair {
    signature::keygen_from_seed(MlDsa87, &[i as u8; 32]).unwrap()
}

fn public() -> &'static [PublicKey] {
    static KEYS: OnceLock<Vec<PublicKey>> = OnceLock::new();
    KEYS.get_or_init(|| {
        (0..7)
            .map(|i| key(i).public_key.as_slice().try_into().unwrap())
            .collect()
    })
}

fn id(i: usize) -> ValidatorId {
    ValidatorId::from_public_key(&public()[i]).unwrap()
}

fn chain() -> Chain {
    Chain::new("step-5b", [0x70; 48], 2).unwrap()
}

// Validators 1 and 3 start trusting the liar before 0 and 2 stop.
// Validator 3 drops honest member 4 for slots 4..=8, then restores it.
const CHANGE: [u64; LIAR] = [7, 5, 6, 4, 3];
const RESTORE: u64 = 9;

fn view(i: usize, first: u64) -> TrustView {
    let subset = |indices: Vec<usize>| {
        let mut members: Vec<_> = indices.into_iter().map(id).collect();
        members.sort();
        let q = members.len() as u16 - 1;
        EssentialSubset::new(members, 1, q).unwrap()
    };
    let removed = i == 3 && first == CHANGE[3];
    let mut subsets = vec![subset((0..4).collect())];
    if !removed {
        subsets.push(subset((0..5).collect()));
    }
    if (i.is_multiple_of(2) && i < LIAR) != (first > 1) || i == 6 {
        subsets.push(subset((0..6).filter(|&j| !removed || j != 4).collect()));
    }
    TrustView::new(chain(), id(i), first, first, subsets).unwrap()
}

// No coin protocol in this fixture. Only this fixed genesis key is allowed.
fn fixture(pk: &[u8; 96]) -> bool {
    *pk == [0x83; 96]
}

fn genesis() -> GenesisConfig {
    let block = key(42);
    let validator = ValidatorId([42; 32]);
    GenesisConfig {
        start_digest: START,
        first_time: STEP,
        initial_validators: BTreeMap::from([(
            validator,
            block
                .public_key
                .as_slice()
                .try_into()
                .map(Box::new)
                .unwrap(),
        )]),
        initial_coin_subsets: BTreeMap::new(),
        initial_coin_keys: BTreeSet::from([(
            validator,
            CoinKey::new([0x83; 96], &fixture).unwrap(),
        )]),
        catalog: RuleCatalog {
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
            ..Default::default()
        },
    }
}

fn proposal(slot: u64, previous: Digest, value: u64) -> Amendment {
    Amendment {
        chain: chain(),
        slot,
        previous,
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value,
        },
    }
}

#[derive(Serialize, Deserialize)]
struct Config {
    i: usize,
    dir: PathBuf,
    view: Vec<u8>,
    interval_ms: u64,
    crash: bool,
    resume: bool,
    reconnect: Vec<(SocketAddr, [u8; 32])>,
}

#[derive(Serialize, Deserialize)]
enum Request {
    Local(Control),
    Absent(Vec<Vec<u8>>),
    Run(Run),
    Attack,
    VerifyAttack,
    CatchUp(SocketAddr),
    Flood(Vec<SocketAddr>),
    Stop,
}

fn signed(signer: &SignatureKeyPair, slot: u64, body: MessageBody) -> Vec<u8> {
    Message {
        sender: ValidatorId::from_public_key(&signer.public_key).unwrap(),
        chain: chain(),
        slot,
        body,
    }
    .encode(Some(signer))
    .unwrap()
}

// Drive the same protected sockets as the validators. A KEY reply after
// the last frame confirms receipt before a short-lived sender exits.
fn send_frames(
    signer: &SignatureKeyPair,
    addr: SocketAddr,
    frames: impl IntoIterator<Item = Vec<u8>>,
    expect_drop: bool,
) {
    assert!(addr.ip().is_loopback());
    let mut peer = CobaltV2Transport::bind(
        "127.0.0.1:0".parse().unwrap(),
        TransportConfig::default(),
        chain().encode(),
        signer,
        BTreeSet::<ValidatorId>::new(),
    )
    .unwrap();
    let end = Instant::now() + WAIT;
    peer.connect(addr).unwrap();
    while peer.peer_id(addr).is_none() {
        peer.poll().unwrap();
        assert!(Instant::now() < end);
    }
    // Confirm the listener with a valid request before any test traffic.
    // Its VIEW or DONT-HAVE reply cannot satisfy the final KEY barrier.
    let confirm = signed(signer, 0, MessageBody::GetView(id(LIAR)));
    peer.try_send(addr, &confirm).unwrap();
    let barrier = (!expect_drop).then(|| signed(signer, 0, MessageBody::GetKey(id(LIAR))));
    let mut pending = frames.into_iter().chain(barrier).peekable();
    loop {
        while let Some(frame) = pending.peek() {
            match peer.try_send(addr, frame) {
                Ok(()) => {
                    pending.next();
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => panic!("{e}"),
            }
        }
        for event in peer.poll().unwrap() {
            if event.requested && event.frame[4 + chain().encode().len() + 40] == 27 {
                assert!(!expect_drop);
                return;
            }
        }
        if peer.peer_id(addr).is_none() {
            assert!(expect_drop);
            return;
        }
        assert!(Instant::now() < end);
        thread::yield_now();
    }
}

const SLOTS: u64 = 10;

#[derive(Clone, Serialize, Deserialize)]
struct Run {
    slots: u64,
    // One listener per slot lets the liar identify the slot even when
    // the victim repeats an interrupted request for an earlier prefix.
    adversary: Vec<SocketAddr>,
    interrupt: Option<(u64, String)>,
}

fn check_report(
    node: &CobaltV2Node<'_>,
    old: &TrustView,
    new: &TrustView,
    report: &[ViewLinkImpact],
) {
    let shared = |local: &TrustView, peer: &TrustView| {
        local
            .subsets()
            .iter()
            .filter(|s| peer.subsets().contains(s))
            .map(|s| SharedSubsetImpact {
                subset: s.clone(),
                liar_limit: 1,
                fail_limit: 1,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(report.len(), LIAR + 1);
    for i in 0..=LIAR {
        let row = report.iter().find(|r| r.peer == id(i)).unwrap();
        let known = i != LIAR;
        if known {
            let peer = node.engine().signed_views()[&id(i)].view();
            assert_eq!(row.status, ViewStatus::Known);
            assert_eq!(row.old_shared, shared(old, peer));
            assert_eq!(
                row.new_shared,
                shared(new, if id(i) == new.owner { new } else { peer })
            );
        } else {
            assert_eq!(row.status, ViewStatus::Unknown);
            assert!(row.old_shared.is_empty() && row.new_shared.is_empty());
        }
        assert_eq!((row.old_linked, row.new_linked), (known, known));
        assert_eq!((row.old_fully_linked, row.new_fully_linked), (known, known));
        assert!(!row.link_lost && !row.full_link_lost);
    }
}

struct Driver {
    run: Run,
    entered: u64,
    prepared: Option<TrustView>,
    attack_connected: bool,
    coin_due: Option<Instant>,
}

impl Driver {
    fn note(&self, cfg: &Config, k: u64, phase: &str) {
        if self
            .run
            .interrupt
            .as_ref()
            .is_some_and(|(slot, name)| (*slot, name.as_str()) == (k, phase))
        {
            fs::write(cfg.dir.join("phase"), phase).unwrap();
        }
    }

    fn drive(&mut self, cfg: &Config, node: &mut CobaltV2Node<'_>) {
        let k = node.engine().lowest_unratified_slot();
        if !self.run.adversary.is_empty() {
            for end in [3, 7, SLOTS] {
                if k > end
                    && !node.engine().is_pruned(end)
                    && node.engine().slot_state().applied_through >= end
                {
                    let listed = node
                        .engine()
                        .ratified()
                        .range(..=end)
                        .map(|(&slot, &v)| (slot, v))
                        .collect::<Vec<_>>();
                    node.mark_block_final(listed.last().unwrap().1.time, listed)
                        .unwrap();
                    let archive = cfg.dir.join(format!("archive-{end}"));
                    fs::create_dir_all(&archive).unwrap();
                    let snapshot = "cobalt-v2.snapshot";
                    if !archive.join(snapshot).exists() {
                        fs::hard_link(cfg.dir.join(snapshot), archive.join(snapshot)).unwrap();
                    }
                    let dropping = cfg.i == 3 && end == 3;
                    if dropping {
                        assert!(!node.engine().view_for_slot(4).trusts(id(4)));
                        assert!(node.engine().active_view_members().contains(&id(4)));
                    }
                    self.note(cfg, end, "pruning");
                    node.prune_finalized().unwrap();
                    assert!(node.engine().is_pruned(end));
                    if dropping {
                        assert!(!node.engine().active_view_members().contains(&id(4)));
                        assert!(node.engine().trusts_in_any_view(id(4)));
                    }
                }
            }
        }
        if k > self.run.slots || node.engine().slot_state().applied_through + 1 != k {
            return;
        }
        let competing = self.run.slots == 1 || (self.run.slots == SLOTS && matches!(k, 3 | 8));
        let time = (2 * k - 1) * STEP;
        if self.entered != k {
            self.entered = k;
            node.advance_time(time).unwrap();
            if k > 1 && node.engine().last_check_t().is_none_or(|t| t < time - STEP) {
                node.tick(time - STEP).unwrap();
            }
            if let Some(&addr) = self.run.adversary.get((k - 1) as usize) {
                self.attack_connected = false;
                node.connect(addr, Some(id(LIAR))).unwrap();
            }
            self.note(cfg, k, "sync");
            if !self.run.adversary.is_empty()
                && (k + 1 == CHANGE[cfg.i] || (cfg.i == 3 && k + 1 == RESTORE))
                && node.engine().view_for_slot(u64::MAX).first_slot < k + 1
            {
                let proposed = view(cfg.i, k + 1);
                assert_ne!(
                    proposed.trusted_list(),
                    node.engine().view_for_slot(k).trusted_list()
                );
                node.control(Control::PrepareViewChange(proposed.encode()))
                    .unwrap();
                self.prepared = Some(proposed);
                self.note(cfg, k, "discovery");
            }
            let previous = node.engine().slot_state().previous;
            for offset in 0..=usize::from(competing) {
                let a = proposal(k, previous, k + 10 * offset as u64);
                if cfg.i == offset {
                    node.propose(a.clone()).unwrap();
                    self.note(cfg, k, "proposing");
                }
                node.operator_yes(a).unwrap();
            }
            // A peer quorum can cause ACCEPT before this validator ticks.
            // A local approval starts its participation in ratification in
            // both cases, including a replay after the process was killed.
            self.note(cfg, k, "approving");
        }
        if let Some(proposed) = &self.prepared {
            if !(0..LIAR).all(|i| node.engine().signed_views().contains_key(&id(i))) {
                return;
            }
            let report = node
                .control(Control::ViewChangeReport)
                .unwrap()
                .view_change_report
                .unwrap();
            let old = node.engine().view_for_slot(k);
            check_report(node, old, proposed, &report);
            let old = old.trusted_list();
            node.control(Control::ConfirmViewChange).unwrap();
            let active = node.engine().active_view_members();
            assert!(old.is_subset(&active));
            assert!(proposed.trusted_list().is_subset(&active));
            self.prepared = None;
        }
        // Let the liar finish its exchange on both sides before ticking for this slot.
        if let Some(&addr) = self.run.adversary.get((k - 1) as usize) {
            let connected = node.peers().any(|(a, _)| a == addr);
            self.attack_connected |= connected;
            let done = cfg
                .dir
                .parent()
                .unwrap()
                .join(format!("attack-slot-{k}-done"));
            if connected || !self.attack_connected || !done.exists() {
                return;
            }
        }
        // In the deterministic crash fixture, use the four incoming
        // CHECKs as the local trigger for the crashing signer's first tick.
        // Both competing ACCEPTs then belong to one durable batch.
        let ready_to_tick = !cfg.crash
            || node
                .engine()
                .stored_messages()
                .iter()
                .filter(|f| f[4 + chain().encode().len() + 40] == 4)
                .count()
                >= LIAR - 1;
        if ready_to_tick
            && node
                .engine()
                .pending()
                .iter()
                .filter(|(s, _)| *s == k)
                .count()
                > usize::from(competing)
            && node.engine().last_check_t().is_none_or(|t| t < time)
        {
            node.tick(
                time + if cfg.i == 2 && k < self.run.slots {
                    STEP
                } else {
                    0
                },
            )
            .unwrap();
            let last = node.engine().last_check_t();
            node.tick(time - 1).unwrap();
            assert_eq!(node.engine().last_check_t(), last);
            self.note(cfg, k, "ratifying");
        }
        // In the exit-99 fixture give the restarting signer the earliest
        // local fixture coin. Other workers keep polling while theirs mature.
        if self.run.slots == 1 && cfg.i != 0 {
            if node.engine().awaiting_binary_coins(k).is_empty()
                && node.engine().awaiting_value_coins(k).is_empty()
            {
                self.coin_due = None;
                return;
            }
            if self.coin_due.get_or_insert_with(Instant::now).elapsed() < Duration::from_secs(3) {
                return;
            }
            self.coin_due = None;
        }
        if let Some((q, r)) = node.engine().awaiting_binary_coins(k).into_iter().next() {
            node.deliver_binary_coin(k, q, r, !competing || q > 0 || r > 0)
                .unwrap();
        } else if let Some(round) = node.engine().awaiting_value_coins(k).into_iter().next() {
            node.deliver_value_coin(k, round, [1; 48]).unwrap();
        }
    }
}

// The sixth process uses the real transport and the same signing scheme.
// Each connection gets a valid initial request, then one side of every
// equivocation. A false signed PORTION closes the session.
fn lies(k: u64, previous: Digest, bit: bool) -> Vec<Message> {
    use MessageBody::*;
    let a = proposal(k, previous, 50 + u64::from(bit));
    let amendment_digest = a.digest().unwrap();
    let time = (2 * k - 1) * STEP;
    let value = Value {
        amendment_digest,
        time,
    };
    let proposer = id(LIAR);
    let round = u32::from(matches!(k, 3 | 8));
    let honest = |fee| Value {
        amendment_digest: proposal(k, previous, fee).digest().unwrap(),
        time,
    };
    let mut values = vec![value, honest(k)];
    values.sort();
    let mut votes = vec![
        (k, Init(a)),
        (
            k,
            Echo {
                proposer,
                amendment_digest,
            },
        ),
        (
            k,
            Ready {
                proposer,
                amendment_digest,
            },
        ),
        (
            0,
            Check {
                time,
                pairs: vec![(k, amendment_digest)],
            },
        ),
        (
            k,
            Accept {
                amendment_digest,
                time,
            },
        ),
        (k, ValueInit { round: 1, value }),
        (k, ValueElect { round, value }),
        (k, ValueCont { round, values }),
        (
            k,
            BinaryInit {
                cob10_round: round,
                round,
                bit,
            },
        ),
        (
            k,
            BinaryAux {
                cob10_round: round,
                round,
                bit,
            },
        ),
        (
            k,
            BinaryConf {
                cob10_round: round,
                round,
                set: postfiat_consensus_cobalt::v2::binary::BitSet::singleton(bit),
            },
        ),
        // Binary FINISH always carries wire round zero.
        (
            k,
            BinaryFinish {
                cob10_round: round,
                round: 0,
                bit,
            },
        ),
        (k, ValueFinish { round, value }),
    ];
    if round == 1 {
        // COB-10 step 3 requires two entries that can both become valid.
        let mut values = vec![honest(k), honest(k + 10)];
        values.sort();
        votes.push((k, ValueCont { round: 0, values }));
    }
    votes
        .into_iter()
        .map(|(slot, body)| Message {
            chain: chain(),
            sender: proposer,
            slot,
            body,
        })
        .collect()
}

struct Adversary<'a> {
    socket: CobaltV2Transport<'a>,
    slot: u64,
    signer: &'a SignatureKeyPair,
    done_marker: PathBuf,
    waiting: BTreeMap<SocketAddr, usize>,
    sides: Option<[Vec<Vec<u8>>; 2]>,
    delivered: BTreeSet<usize>,
}

impl<'a> Adversary<'a> {
    fn new(slot: u64, signer: &'a SignatureKeyPair, done_marker: PathBuf) -> Self {
        let socket = CobaltV2Transport::bind(
            "127.0.0.1:0".parse().unwrap(),
            TransportConfig::default(),
            chain().encode(),
            signer,
            (0..LIAR).map(id).collect::<BTreeSet<_>>(),
        )
        .unwrap();
        Self {
            socket,
            slot,
            signer,
            done_marker,
            waiting: BTreeMap::new(),
            sides: None,
            delivered: BTreeSet::new(),
        }
    }

    fn side_delivered(&self, side: bool) -> bool {
        self.delivered.iter().any(|&i| {
            let first = if i == 3 && self.slot >= RESTORE {
                RESTORE
            } else if self.slot >= CHANGE[i] {
                CHANGE[i]
            } else {
                1
            };
            (i > 1) == side && view(i, first).trusts(id(LIAR))
        })
    }

    fn both_sides_delivered(&self) -> bool {
        self.side_delivered(false) && self.side_delivered(true)
    }

    fn poll(&mut self) {
        for event in self.socket.poll().unwrap() {
            let i = (0..LIAR).find(|i| id(*i).0 == event.peer_id).unwrap();
            let code = event.frame[4 + chain().encode().len() + 40];
            if code == 24 {
                self.waiting.insert(event.addr, i);
                if i == 0 && self.sides.is_none() {
                    // Learn the actual parent from the proposer's signed INIT.
                    let request = MessageBody::GetMessages {
                        first_slot: self.slot,
                        first_time: 0,
                        senders: vec![],
                        start: 0,
                        mark: Digest([0; 48]),
                    };
                    self.socket
                        .try_send(event.addr, &signed(self.signer, 0, request))
                        .unwrap();
                }
            } else if i == 0 && code == 1 && self.sides.is_none() {
                let msg = Message::decode(&event.frame, Some(&public()[0]), &fixture).unwrap();
                let MessageBody::Init(a) = msg.body else {
                    unreachable!()
                };
                assert_eq!(a.slot, self.slot);
                self.sides = Some([false, true].map(|bit| {
                    let mut frames = vec![signed(self.signer, 0, MessageBody::GetKey(id(LIAR)))];
                    frames.extend(
                        lies(self.slot, a.previous, bit)
                            .into_iter()
                            .map(|m| m.encode(Some(self.signer)).unwrap()),
                    );
                    frames.push(signed(self.signer, 0, MessageBody::GetKey(id(0))));
                    frames
                }));
            } else if event.answered == Some(SingleTarget::Key(id(0).0)) {
                // The trailing KEY reply is a barrier for the preceding votes.
                let corrupt = MessageBody::Portion {
                    request_digest: Digest([0xff; 48]),
                    count: 0,
                    more: 0,
                };
                self.socket
                    .try_send(event.addr, &signed(self.signer, 0, corrupt))
                    .unwrap();
                self.delivered.insert(i);
                if self.both_sides_delivered() && !self.done_marker.exists() {
                    fs::write(&self.done_marker, []).unwrap();
                }
            }
        }
        // Start both sides together once one validator from each side is connected
        // so a killed fifth process cannot trigger the 10-second portion timeout.
        let both_waiting =
            self.waiting.values().any(|&i| i <= 1) && self.waiting.values().any(|&i| i > 1);
        if self.delivered.is_empty() && !both_waiting {
            return;
        }
        if let Some(sides) = &self.sides {
            for (addr, i) in std::mem::take(&mut self.waiting) {
                if self.socket.peer_id(addr).is_some() {
                    for frame in &sides[usize::from(i > 1)] {
                        self.socket.try_send(addr, frame).unwrap();
                    }
                }
            }
        }
    }
}

fn flood(signer: &SignatureKeyPair, targets: Vec<SocketAddr>) {
    let init = signed(signer, 1, MessageBody::Init(proposal(1, START, 70)));
    // Keep the local chain header so the malformed vote reaches the node.
    // A missing or foreign chain closes the socket before dispatch.
    let mut malformed = init.clone();
    malformed[4 + chain().encode().len() + 40] = 0xff;
    let mut bad = init.clone();
    *bad.last_mut().unwrap() ^= 1;
    // Only one connection per identity is allowed. Wait for each drop
    // before reconnecting with the same signer for the next classifier.
    for addr in targets {
        // The transport rejects oversized lengths before encryption.
        // Its bounded_writes_and_oversized_disconnect test covers the wire case.
        for (frame, count) in [
            (malformed.clone(), 12),
            (bad.clone(), 8),
            (init.clone(), 96),
        ] {
            send_frames(signer, addr, std::iter::repeat_n(frame, count), true);
        }
    }
}

fn reply(status: &Status) {
    println!("COBALT {}", serde_json::to_string(status).unwrap());
    io::stdout().flush().unwrap();
}

#[test]
fn cobalt_v2_child_worker() {
    let Some(path) = std::env::var_os(WORKER) else {
        return;
    };
    let cfg: Config = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let signer = key(cfg.i);
    let mut config = NodeConfig::new(
        "127.0.0.1:0".parse().unwrap(),
        TrustView::decode(&cfg.view).unwrap(),
        genesis(),
    );
    if cfg.i != 6 {
        config.known_keys = public()[..6].to_vec();
    }
    config.sync_interval = Duration::from_millis(cfg.interval_ms);
    config.initial_now_ms = Some(2 * SLOTS * STEP);
    // Small enough to cut a proof stream, large enough to fill eight
    // concurrent text requests before any answer can pass the portion.
    config.portion_max_bytes = 680_000;
    let mut node = if cfg.resume {
        CobaltV2Node::open_existing(&cfg.dir, config, &signer, &fixture)
    } else {
        CobaltV2Node::create_new(&cfg.dir, config, &signer, &fixture)
    }
    .unwrap();
    if cfg.crash {
        let path = cfg.dir.join("interrupted.json");
        node.after_commit_before_send = Some(Box::new(move |_, sends| {
            let batch: Vec<_> = sends
                .iter()
                .filter(|s| s.recipient.is_none())
                .map(|s| &s.frame)
                .collect();
            if !batch.is_empty() {
                fs::write(&path, serde_json::to_vec(&batch).unwrap()).unwrap();
                std::process::exit(99);
            }
        }));
    }
    for &(addr, peer) in &cfg.reconnect {
        node.connect(addr, Some(ValidatorId(peer))).unwrap();
    }
    reply(&node.status(0).unwrap());
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            if tx
                .send(serde_json::from_str::<Request>(&line.unwrap()).unwrap())
                .is_err()
            {
                break;
            }
        }
    });
    let mut driver: Option<Driver> = None;
    let mut attacks: Vec<Adversary> = Vec::new();
    let mut catch_up = None;
    let mut interrupted = None;
    let mut resumed = false;
    loop {
        let headers = node.traffic().received.get(&31).copied().unwrap_or(0);
        node.poll().unwrap();
        if let Some(addr) = catch_up {
            if !resumed {
                if let Some(request) = node.open_portion_request(addr) {
                    if let Some(expected) = &interrupted {
                        assert_eq!(expected, &request, "first request on replacement socket");
                        resumed = true;
                        fs::write(cfg.dir.join("resumed"), request.digest().unwrap().0).unwrap();
                    } else if matches!(request.body, MessageBody::GetMessages { start: 1, .. })
                        && node.traffic().received.get(&31).copied().unwrap_or(0) > headers
                    {
                        // Drop after the signed continuation header but before
                        // receiving its promised body. Reuse this validator ID.
                        interrupted = Some(request);
                        node.disconnect(addr);
                        node.connect(addr, Some(id(0))).unwrap();
                    }
                }
            }
        }
        for a in &mut attacks {
            a.poll();
        }
        if let Some(d) = &mut driver {
            d.drive(&cfg, &mut node);
        }
        let result = match rx.recv_timeout(Duration::from_millis(1)) {
            Ok(Request::Run(run)) => {
                driver = Some(Driver {
                    run,
                    entered: 0,
                    prepared: None,
                    attack_connected: false,
                    coin_due: None,
                });
                node.status(0)
            }
            Ok(Request::Attack) => {
                assert_eq!(cfg.i, LIAR);
                let root = cfg.dir.parent().unwrap();
                attacks = (1..=SLOTS)
                    .map(|k| Adversary::new(k, &signer, root.join(format!("attack-slot-{k}-done"))))
                    .collect();
                let addresses: Vec<_> = attacks
                    .iter()
                    .map(|a| a.socket.local_addr().unwrap())
                    .collect();
                fs::write(
                    cfg.dir.join("listeners"),
                    serde_json::to_vec(&addresses).unwrap(),
                )
                .unwrap();
                node.status(0)
            }
            Ok(Request::VerifyAttack) => {
                assert_eq!(attacks.len(), SLOTS as usize);
                for a in &attacks {
                    for side in [false, true] {
                        assert!(
                            a.side_delivered(side),
                            "slot {} side {side} delivered {:?}",
                            a.slot,
                            a.delivered
                        );
                    }
                    assert_eq!(a.socket.peers().count(), 0);
                }
                node.status(0)
            }
            Ok(Request::CatchUp(addr)) => {
                catch_up = Some(addr);
                node.connect(addr, Some(id(0))).unwrap();
                node.status(0)
            }
            Ok(Request::Local(c)) => node.control(c),
            Ok(Request::Absent(batch)) => {
                assert!(batch
                    .iter()
                    .all(|f| !node.engine().stored_messages().contains(f)));
                node.status(0)
            }
            Ok(Request::Flood(targets)) => {
                assert_eq!(cfg.i, LIAR);
                flood(&signer, targets);
                node.status(0)
            }
            Ok(Request::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
        };
        reply(&result.unwrap());
    }
}

struct Process {
    child: Child,
    responses: mpsc::Receiver<Status>,
    addr: SocketAddr,
}

impl Process {
    fn spawn(config: &Config) -> Self {
        fs::create_dir_all(&config.dir).unwrap();
        let path = config.dir.join("config.json");
        fs::write(&path, serde_json::to_vec(config).unwrap()).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("cobalt_v2_child_worker")
            .arg("--nocapture")
            .env(WORKER, path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = child.stdout.take().unwrap();
        let (tx, responses) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                let line = line.unwrap();
                if let Some((_, json)) = line.split_once("COBALT ") {
                    if tx
                        .send(serde_json::from_str::<Status>(json).unwrap())
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });
        let init = responses.recv_timeout(WAIT).expect("worker startup");
        assert_eq!(init.connections, 0); // Dials authenticate asynchronously in poll().
        Self {
            child,
            responses,
            addr: init.address,
        }
    }

    fn send(&mut self, command: &Request) -> io::Result<()> {
        writeln!(
            self.child.stdin.as_mut().unwrap(),
            "{}",
            serde_json::to_string(command)?
        )
    }

    fn recv(&self) -> Option<Status> {
        match self.responses.recv_timeout(WAIT) {
            Ok(status) => Some(status),
            Err(mpsc::RecvTimeoutError::Disconnected) => None,
            Err(e) => panic!("child {}: {e}", self.child.id()),
        }
    }

    fn stop(&mut self) {
        self.send(&Request::Stop).unwrap();
        assert!(self.child.wait().unwrap().success());
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if self.child.try_wait().unwrap().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn load(dir: &Path) -> StoredState {
    let store = CobaltV2DiskStore::open(dir).unwrap();
    decode_snapshot(store.load_existing().unwrap().unwrap(), &fixture).unwrap()
}

struct Cluster {
    processes: Vec<Process>,
    configs: Vec<Config>,
    root: tempfile::TempDir,
    interrupted: Vec<StoredState>,
    killed_types: BTreeSet<u8>,
    runs: Vec<Run>,
}

impl Cluster {
    fn new(interval_ms: u64, crash: bool, uniform: bool) -> Self {
        let mut c = Self {
            processes: Vec::new(),
            configs: Vec::new(),
            root: tempfile::tempdir().unwrap(),
            interrupted: Vec::new(),
            killed_types: BTreeSet::new(),
            runs: Vec::new(),
        };
        for i in 0..6 {
            c.add(interval_ms, crash && i == 0, uniform);
        }
        let pids: BTreeSet<_> = c.processes.iter().map(|p| p.child.id()).collect();
        assert_eq!(pids.len(), 6);
        for i in 0..LIAR {
            for j in i + 1..LIAR {
                let addr = c.processes[j].addr;
                c.call(i, Control::Connect(addr, Some(id(j).0)));
            }
        }
        c.configs[0].reconnect = (1..LIAR).map(|j| (c.processes[j].addr, id(j).0)).collect();

        c
    }

    fn add(&mut self, interval_ms: u64, crash: bool, uniform: bool) {
        let i = self.configs.len();
        let config = Config {
            i,
            dir: self.root.path().join(i.to_string()),
            view: if uniform {
                let mut members: Vec<_> = (0..6).map(id).collect();
                members.sort();
                TrustView::new(
                    chain(),
                    id(i),
                    1,
                    1,
                    vec![EssentialSubset::new(members, 1, 5).unwrap()],
                )
                .unwrap()
                .encode()
            } else {
                view(i, 1).encode()
            },
            resume: false,
            interval_ms,
            crash,
            reconnect: vec![],
        };
        self.processes.push(Process::spawn(&config));
        self.configs.push(Config {
            resume: true,
            ..config
        });
    }

    fn honest(&self) -> Vec<SocketAddr> {
        self.processes[..LIAR].iter().map(|p| p.addr).collect()
    }

    fn interrupted_commit(&mut self) {
        let p = &mut self.processes[0];
        let status = p.child.wait().unwrap();
        assert!(!status.success());
        assert_eq!(status.code(), Some(99));
        let dir = &self.configs[0].dir;
        let batch: Vec<Vec<u8>> =
            serde_json::from_slice(&fs::read(dir.join("interrupted.json")).unwrap()).unwrap();
        let disk = load(dir);
        assert!(!batch.is_empty());
        for frame in &batch {
            assert!(disk.stored_frames.contains(frame));
            let msg = Message::decode(frame, Some(&public()[0]), &fixture).unwrap();
            self.killed_types.insert(msg.body.type_code());
            match msg.body {
                MessageBody::BinaryFinish {
                    cob10_round, bit, ..
                } => {
                    // FINISH uses wire round 0 even if it took more than
                    // one binary round to agree. Check the actual frozen round.
                    let (_, decision) = disk.stored_coins[&1]
                        .binary
                        .iter()
                        .rev()
                        .find(|(q, _)| *q == cob10_round)
                        .unwrap();
                    assert_eq!((decision.est, decision.coin), (bit, bit));
                    assert!(batch.iter().any(|f| matches!(Message::decode(f, Some(&public()[0]), &fixture).unwrap().body,
                        MessageBody::BinaryInit { cob10_round: q, round, bit: b } if q == cob10_round && b == bit && round == decision.round+1)));
                }
                MessageBody::ValueInit { round, value } => {
                    assert!(disk.stored_coins[&1]
                        .value
                        .iter()
                        .any(|d| d.round + 1 == round && d.est == value));
                }
                _ => {}
            }
        }
        for peer in &mut self.processes[1..LIAR] {
            peer.send(&Request::Absent(batch.clone())).unwrap();
            peer.recv().unwrap();
        }
        self.interrupted.push(disk);
        let old = self.processes[0].child.id();
        self.processes[0] = Process::spawn(&self.configs[0]);
        assert_ne!(old, self.processes[0].child.id());
        self.processes[0]
            .send(&Request::Run(self.runs[0].clone()))
            .unwrap();
        let _ = self.processes[0].recv();
    }

    fn call(&mut self, i: usize, command: Control) -> Status {
        loop {
            let p = &mut self.processes[i];
            if p.send(&Request::Local(command.clone())).is_ok() {
                if let Some(s) = p.recv() {
                    return s;
                }
            }
            assert!(self.configs[i].crash, "validator {i} exited unexpectedly");
            self.interrupted_commit();
        }
    }

    fn run(&mut self, runs: Vec<Run>) {
        self.runs = runs;
        for (i, run) in self.runs.iter().enumerate() {
            self.processes[i].send(&Request::Run(run.clone())).unwrap();
        }
        for i in 0..LIAR {
            self.processes[i].recv().unwrap();
        }
    }

    fn convergence(&mut self, slots: u64) -> Status {
        let end = Instant::now() + WAIT * 5;
        let mut result: Option<Status> = None;
        for i in 0..LIAR {
            loop {
                let s = self.call(i, Control::Status((2 * slots - 1) * STEP));
                if s.slot_state.applied_through == slots && s.complete {
                    if let Some(other) = &result {
                        assert_eq!(other.ratified, s.ratified);
                        assert_eq!(other.slot_state, s.slot_state);
                    } else {
                        result = Some(s);
                    }
                    break;
                }
                assert!(Instant::now() < end, "validator {i} applied {} pending {} coins {:?}/{:?} connections {} traffic {:?}",s.slot_state.applied_through,s.pending,s.binary_coins,s.value_coins,s.connections,s.traffic);
                thread::sleep(Duration::from_millis(25));
            }
        }
        result.unwrap()
    }

    fn stop_and_load(&mut self, i: usize) -> StoredState {
        self.processes[i].stop();
        load(&self.configs[i].dir)
    }
}

// Compare authenticated payloads over the union of every incarnation's
// durable sends. A vote recovered by GET-MESSAGES is the very same frame.
fn check_history(i: usize, logs: &[&StoredState]) {
    let owner = id(i);
    let mut votes = BTreeMap::new();
    let mut estimates = BTreeMap::new();
    let mut conts: BTreeMap<_, Vec<BTreeSet<Value>>> = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut check = |key, est| {
        if let Some(old) = estimates.insert(key, est) {
            assert_eq!(old, est);
        }
    };
    for state in logs {
        for (&k, c) in &state.stored_coins {
            for (q, d) in &c.binary {
                check((k, 0, *q, d.round), (d.coin, d.est, None));
            }
            for d in &c.value {
                check((k, 1, d.round, 0), (false, false, Some((d.coin, d.est))));
            }
        }
        for f in &state.stored_frames {
            let start = 4 + chain().encode().len();
            if f[start..start + 32] != owner.0 || !seen.insert(f) {
                continue;
            }
            let msg = Message::decode(f, Some(&public()[i]), &fixture).unwrap();
            use MessageBody::*;
            let scope = match &msg.body {
                Init(a) => a.digest().unwrap().0.to_vec(),
                Echo {
                    proposer,
                    amendment_digest,
                }
                | Ready {
                    proposer,
                    amendment_digest,
                } => [proposer.0.as_slice(), &amendment_digest.0].concat(),
                Check { time, .. } => time.to_be_bytes().to_vec(),
                Accept {
                    amendment_digest,
                    time,
                } => [amendment_digest.0.as_slice(), &time.to_be_bytes()].concat(),
                ValueElect { round, .. } | ValueFinish { round, .. } => {
                    round.to_be_bytes().to_vec()
                }
                ValueInit { round, value } => {
                    [round.to_be_bytes().as_slice(), &value.encode()].concat()
                }
                ValueCont { round, values } => {
                    let sets = conts.entry((msg.slot, *round)).or_default();
                    let set = values.iter().copied().collect();
                    assert!(sets
                        .iter()
                        .all(|s| s.is_subset(&set) || s.is_superset(&set)));
                    sets.push(set);
                    continue;
                }
                BinaryInit {
                    cob10_round,
                    round,
                    bit,
                } => [
                    cob10_round.to_be_bytes().as_slice(),
                    &round.to_be_bytes(),
                    &[*bit as u8],
                ]
                .concat(),
                BinaryAux {
                    cob10_round, round, ..
                }
                | BinaryConf {
                    cob10_round, round, ..
                } => [cob10_round.to_be_bytes(), round.to_be_bytes()].concat(),
                BinaryFinish { cob10_round, .. } => cob10_round.to_be_bytes().to_vec(),
                other => panic!("unexpected own message {other:?}"),
            };
            let key = (msg.slot, msg.body.type_code(), scope);
            if let Some(old) = votes.insert(key, f) {
                assert_eq!(old, f);
            }
        }
    }
    assert!(!votes.is_empty());
}

fn plain(slots: u64) -> Vec<Run> {
    vec![
        Run {
            slots,
            adversary: vec![],
            interrupt: None
        };
        LIAR
    ]
}

/// Loopback process fixture. The parent supplies peer lists and deterministic
/// kill points. Workers use seeded keys, shortened `sync_interval` (1–3s where
/// accelerated), `portion_max_bytes = 680_000`, preset virtual clock ticks and
/// deterministic proposals. The attack run synchronizes the two sides before
/// ticking. Coins come from a scripted oracle until STEP 6. Workers call `mark_block_final`
/// unilaterally until STEP 7. The crash test uses a deterministic post-fsync,
/// pre-dispatch exit hook. These tests cover neither live coins nor block finality.
#[test]
fn six_processes_stagger_views_survive_external_kills_and_bootstrap_a_seventh() {
    let mut c = Cluster::new(3_000, false, false);
    c.processes[LIAR].send(&Request::Attack).unwrap();
    c.processes[LIAR].recv().unwrap();
    let adversary: Vec<SocketAddr> =
        serde_json::from_slice(&fs::read(c.configs[LIAR].dir.join("listeners")).unwrap()).unwrap();
    let mut seed = 0xc0ba_175b_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut order = [0, 1, 2, 3, 4];
    for j in (1..LIAR).rev() {
        order.swap(j, random() as usize % (j + 1));
    }
    let phases = ["sync", "discovery", "ratifying", "pruning", "approving"];
    let mut runs = plain(SLOTS);
    for (j, &i) in order.iter().enumerate() {
        runs[i].adversary = adversary.clone();
        runs[i].interrupt = Some((2 * j as u64 + 1, phases[j].to_owned()));
    }
    c.run(runs);
    let mut killed = BTreeMap::new();
    for (j, i) in order.into_iter().enumerate() {
        let marker = c.configs[i].dir.join("phase");
        let end = Instant::now() + WAIT * 3;
        while !marker.exists() {
            assert!(c.processes[i].child.try_wait().unwrap().is_none());
            if Instant::now() >= end {
                for peer in 0..LIAR {
                    let s = c.call(peer, Control::Status(0));
                    eprintln!("validator {peer} applied {} pending {} coins {:?}/{:?} peers {} traffic {:?}",s.slot_state.applied_through,s.pending,s.binary_coins,s.value_coins,s.connections,s.traffic);
                }
                panic!("never reached {}", phases[j]);
            }
            thread::sleep(Duration::from_millis(1));
        }
        thread::sleep(Duration::from_millis(random() % 9));
        let child = &mut c.processes[i].child;
        child.kill().unwrap();
        let status = child.wait().unwrap();
        #[cfg(unix)]
        assert_eq!(
            std::os::unix::process::ExitStatusExt::signal(&status),
            Some(9)
        );
        assert!(!status.success());
        eprintln!(
            "killed validator {i} during {} at slot {}",
            phases[j],
            2 * j + 1
        );
        killed.insert(i, load(&c.configs[i].dir));
        c.configs[i].reconnect = (0..LIAR)
            .filter(|&p| p != i)
            .map(|p| (c.processes[p].addr, id(p).0))
            .collect();
        c.processes[i] = Process::spawn(&c.configs[i]);
        c.processes[i]
            .send(&Request::Run(c.runs[i].clone()))
            .unwrap();
        c.processes[i].recv().unwrap();
    }
    assert_eq!(killed.len(), LIAR);
    let expected = c.convergence(SLOTS);
    let mut previous = START;
    let mut last = 0;
    for k in 1..=SLOTS {
        let (digest, time) = &expected.ratified[&k];
        assert!(*time > last);
        last = *time;
        assert!([k, k + 10].into_iter().any(|v| proposal(k, previous, v)
            .digest()
            .unwrap()
            .0
            .as_slice()
            == digest));
        previous = Digest(digest.as_slice().try_into().unwrap());
    }
    c.processes[LIAR].send(&Request::VerifyAttack).unwrap();
    c.processes[LIAR].recv().unwrap();
    newcomer(&mut c, &expected);
    let mut changes = BTreeSet::new();
    let mut seen_lies = BTreeSet::new();
    let mut step_three = BTreeSet::new();
    for i in 0..LIAR {
        let disk = c.stop_and_load(i);
        let archives: Vec<_> = [3, 7, SLOTS]
            .map(|k| load(&c.configs[i].dir.join(format!("archive-{k}"))))
            .into_iter()
            .collect();
        let mut history: Vec<_> = archives.iter().collect();
        history.extend([&killed[&i], &disk]);
        check_history(i, &history);
        let mut installed = vec![view(i, 1), view(i, CHANGE[i])];
        if i == 3 {
            installed.push(view(i, RESTORE));
            assert!(disk.views[2].trusts(id(4)));
        }
        assert_eq!(disk.views, installed);
        assert!(changes.insert(disk.views[1].first_slot));
        assert_eq!(disk.pruned_slots.len(), SLOTS as usize);
        assert_eq!(disk.retained_texts.len(), SLOTS as usize);
        assert!(disk.stored_coins.is_empty());
        assert!(disk
            .stored_frames
            .iter()
            .all(|f| matches!(f[4 + chain().encode().len() + 40], 5 | 8 | 12)));
        for state in archives {
            for frame in state.stored_frames {
                let offset = 4 + chain().encode().len();
                if frame[offset..offset + 32] == id(LIAR).0 {
                    let msg = Message::decode(&frame, Some(&public()[LIAR]), &fixture).unwrap();
                    // CHECK is on wire slot zero. Its signed pairs bind it to k.
                    seen_lies.insert((i > 1, msg.digest().unwrap()));
                } else if frame[offset..offset + 32] == id(i).0
                    && matches!(frame[offset + 40], 9 | 10)
                {
                    let msg = Message::decode(&frame, Some(&public()[i]), &fixture).unwrap();
                    match msg.body {
                        MessageBody::ValueCont { round: 0, values } if values.len() >= 2 => {
                            step_three.insert((i, msg.slot, 9));
                        }
                        MessageBody::BinaryInit {
                            cob10_round: 0,
                            round: 0,
                            bit: false,
                        } => {
                            step_three.insert((i, msg.slot, 10));
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    let mut previous = START;
    for k in 1..=SLOTS {
        for side in [false, true] {
            let mut types = BTreeSet::new();
            for msg in lies(k, previous, side) {
                let code = msg.body.type_code();
                assert!(
                    seen_lies.contains(&(side, msg.digest().unwrap())),
                    "missing signed type {code} in slot {k} on side {side}"
                );
                types.insert(code);
            }
            assert_eq!(types, (1..=13).collect());
            if matches!(k, 3 | 8) {
                assert!((0..LIAR).any(|i| (i > 1) == side
                    && step_three.contains(&(i, k, 9))
                    && step_three.contains(&(i, k, 10))));
            }
        }
        previous = Digest(expected.ratified[&k].0.as_slice().try_into().unwrap());
    }
    c.processes[LIAR].stop();
}

#[test]
fn six_processes_kill_between_every_disk_write_and_send_never_contradicts() {
    let mut c = Cluster::new(2_000, true, true);
    c.run(plain(1));
    let result = c.convergence(1);
    assert_eq!(c.killed_types, (1..=13).collect());
    eprintln!(
        "{} exits with code 99 covering vote types {:?}",
        c.interrupted.len(),
        c.killed_types
    );
    // The sixth validator, offline during the interruptions, also recovers.
    let source = c.processes[1].addr;
    c.call(5, Control::Connect(source, None));
    let last = c.catch_up(5, &result);
    assert_eq!(last.ratified, result.ratified);
    for i in 0..6 {
        let disk = c.stop_and_load(i);
        let mut history = Vec::new();
        if i == 0 {
            for state in &c.interrupted {
                assert!(disk.stored_frames.starts_with(&state.stored_frames));
            }
            history.extend(&c.interrupted);
        }
        history.push(&disk);
        check_history(i, &history);
    }
}

impl Cluster {
    fn catch_up(&mut self, i: usize, expected: &Status) -> Status {
        let end = Instant::now() + WAIT;
        let mut asked_others = false;
        loop {
            let state = self.call(i, Control::Status(0));
            // A source can prune with a quorum of four under its own view.
            // Retain the newcomer's five-vote requirement and recover any
            // votes absent from that archive from the other proof holders.
            if i == 6 && !asked_others && self.configs[i].dir.join("resumed").exists() {
                for other in 1..LIAR {
                    self.call(
                        i,
                        Control::Connect(self.processes[other].addr, Some(id(other).0)),
                    );
                }
                asked_others = true;
            }
            if state.slot_state.applied_through == expected.slot_state.applied_through {
                assert_eq!(state.slot_state, expected.slot_state);
                assert_eq!(state.ratified, expected.ratified);
                return state;
            }
            assert!(Instant::now() < end, "catch-up stalled {:?}", state.traffic);
            thread::sleep(Duration::from_millis(10));
        }
    }
}

fn newcomer(c: &mut Cluster, expected: &Status) {
    let before = c.call(0, Control::Status(0)).traffic.sync_answers;
    c.add(1_000, false, false);
    let empty = c.call(6, Control::Status(0));
    assert_eq!(empty.known_keys, 1);
    assert!(empty.ratified.is_empty());
    let addr = c.processes[0].addr;
    c.processes[6].send(&Request::CatchUp(addr)).unwrap();
    c.processes[6].recv().unwrap();
    let status = c.catch_up(6, expected);
    assert_eq!(status.traffic.charge_drops, 0);
    assert_eq!(status.traffic.peak_text_fetches, 8);
    assert!(status.traffic.received[&23] >= SLOTS);
    assert!(status.traffic.continued_portions > 0);
    assert!(status.traffic.resumed_portions > 0);
    assert!(c.configs[6].dir.join("resumed").exists());
    for kind in [22, 24, 26] {
        assert!(status.traffic.sent[&kind] > 0);
    }
    for kind in [23, 27, 31] {
        assert!(status.traffic.received[&kind] > 0);
    }
    let after = c.call(0, Control::Status(0)).traffic.sync_answers;
    let sent: BTreeSet<_> = after
        .iter()
        .filter_map(|(&k, &v)| (v > before.get(&k).copied().unwrap_or(0)).then_some(k))
        .collect();
    assert_eq!(sent, BTreeSet::from([5, 8, 12, 31]));
    assert_eq!(status.last_check, None);
    let z = status.ratified[&SLOTS].1;
    let entries = status
        .ratified
        .iter()
        .map(|(&k, (d, time))| (k, d.clone(), *time))
        .collect();
    c.call(6, Control::MarkBlockFinal(z, entries));
    let checked = c.call(6, Control::Tick(z + STEP));
    assert_eq!(checked.last_check, Some(z + STEP));
    let newcomer = c.stop_and_load(6);
    check_history(6, &[&newcomer]);
    let mut proof = BTreeSet::new();
    let mut checks = vec![];
    for frame in &newcomer.stored_frames {
        let offset = 4 + chain().encode().len();
        if frame[offset..offset + 32] != id(6).0 {
            continue;
        }
        let msg = Message::decode(frame, Some(&public()[6]), &fixture).unwrap();
        let k = msg.slot;
        match msg.body {
            MessageBody::Accept {
                amendment_digest,
                time,
            } => {
                assert_eq!(expected.ratified[&k], (amendment_digest.0.to_vec(), time));
                proof.insert((k, 5, 0));
            }
            MessageBody::ValueFinish { round, value } => {
                assert_eq!(
                    expected.ratified[&k],
                    (value.amendment_digest.0.to_vec(), value.time)
                );
                proof.insert((k, 8, round));
            }
            MessageBody::BinaryFinish { cob10_round, .. } => {
                proof.insert((k, 12, cob10_round));
            }
            MessageBody::Check { time, .. } => checks.push(time),
            _ => {}
        }
    }
    assert_eq!(checks, [z + STEP]);
    for k in 1..=SLOTS {
        let r = proof
            .iter()
            .find(|(slot, code, _)| *slot == k && *code == 8)
            .unwrap()
            .2;
        assert!(proof.contains(&(k, 5, 0)));
        for q in 0..=r {
            assert!(proof.contains(&(k, 12, q)));
        }
    }
    c.processes[6] = Process::spawn(&c.configs[6]);
    let reloaded = c.call(6, Control::Status(z));
    assert!(reloaded.complete);
    assert_eq!(reloaded.last_check, Some(z + STEP));
    assert_eq!(reloaded.ratified, expected.ratified);
    assert_eq!(reloaded.slot_state, expected.slot_state);
    c.processes[6].stop();
}

#[test]
fn liar_tcp_flood_disconnects_liar_without_holding_up_honest_processes() {
    let mut c = Cluster::new(10_000, false, true);
    let peers = c.honest();
    c.processes[LIAR].send(&Request::Flood(peers)).unwrap();
    c.run(plain(2));
    c.processes[LIAR].recv().unwrap();
    let second = c.convergence(2);
    assert_eq!(second.ratified.len(), 2);
    for i in 0..LIAR {
        let s = c.call(i, Control::Status(2 * STEP));
        assert_eq!(s.connections, 4);
        assert!(
            s.traffic.malformed > 0 && s.traffic.duplicates > 0 && s.traffic.bad_signatures > 0
        );
        assert_eq!(s.traffic.charge_drops, 3);
    }
    for p in &mut c.processes {
        p.stop();
    }
}
