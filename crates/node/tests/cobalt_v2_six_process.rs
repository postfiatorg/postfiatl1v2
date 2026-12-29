//! The parent supplies only local commands. All agreement, recovery and
//! directory traffic between validators crosses real loopback TCP streams.
use postfiat_consensus_cobalt::v2::{
    slots::{GenesisConfig, RuleCatalog, SettingRule, StoredState, CHECK_INTERVAL_MS as STEP},
    wire::{
        Amendment, AmendmentBody, Chain, CoinKey, Digest, EssentialSubset, Message, MessageBody,
        PublicKey, TrustView, ValidatorId, Value,
    },
};
use postfiat_crypto_provider::{signature, SignatureKeyPair, SignatureScheme::MlDsa87};
use postfiat_network::cobalt_v2::{CobaltV2Transport, TransportConfig};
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
const WAIT: Duration = Duration::from_secs(90);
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

fn view(i: usize, first: u64, extra: bool) -> TrustView {
    let subset = |n: usize| {
        let mut members: Vec<_> = (0..n).map(id).collect();
        members.sort();
        EssentialSubset::new(members, 1, n as u16 - 1).unwrap()
    };
    let mut subsets = vec![subset(6)];
    if extra {
        subsets.push(subset(5));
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
    reconnect: Vec<(SocketAddr, [u8; 32])>,
}

#[derive(Serialize, Deserialize)]
enum Request {
    Local(Control),
    Absent(Vec<Vec<u8>>),
    Lie(Vec<SocketAddr>),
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
        TransportConfig {
            timeout: WAIT,
            ..Default::default()
        },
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

fn equivocate(signer: &SignatureKeyPair, targets: Vec<SocketAddr>) {
    for (i, addr) in targets.into_iter().enumerate() {
        let a = proposal(1, START, 50 + (i % 2) as u64);
        let value = Value {
            amendment_digest: a.digest().unwrap(),
            time: STEP,
        };
        let frames = [
            (1, MessageBody::Init(a)),
            (
                0,
                MessageBody::Check {
                    time: STEP,
                    pairs: vec![(1, value.amendment_digest)],
                },
            ),
            (1, MessageBody::ValueElect { round: 0, value }),
            (
                1,
                MessageBody::BinaryFinish {
                    cob10_round: 0,
                    round: 0,
                    bit: i % 2 == 0,
                },
            ),
        ]
        .map(|(slot, body)| signed(signer, slot, body));
        send_frames(signer, addr, frames, false);
    }
}

fn flood(signer: &SignatureKeyPair, targets: Vec<SocketAddr>) {
    let init = signed(signer, 1, MessageBody::Init(proposal(1, START, 70)));
    let mut bad = init.clone();
    *bad.last_mut().unwrap() ^= 1;
    // Only one connection per identity is allowed. Wait for each drop
    // before reconnecting with the same signer for the next classifier.
    for addr in targets {
        // The transport rejects oversized lengths before encryption.
        // Its bounded_writes_and_oversized_disconnect test covers the wire case.
        for (frame, count) in [
            (vec![0, 0, 0, 1, 0xff], 12),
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
    // A debug build can spend several seconds per peer serializing and
    // syncing a snapshot. Allow the full control deadline for a partial
    // TCP read or write. The protocol retry clock remains independent.
    config.transport.timeout = WAIT;
    let mut node = CobaltV2Node::open(&cfg.dir, config, &signer, &fixture).unwrap();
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
    for (addr, peer) in cfg.reconnect {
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
    loop {
        node.poll().unwrap();
        let result = match rx.recv_timeout(Duration::from_millis(1)) {
            // A FINISH relay may have overtaken a scheduled external coin.
            Ok(Request::Local(Control::BinaryCoin(k, q, r, _)))
                if !node.engine().awaiting_binary_coins(k).contains(&(q, r)) =>
            {
                node.status(0)
            }
            Ok(Request::Local(c)) => node.control(c),
            Ok(Request::Absent(batch)) => {
                assert!(batch
                    .iter()
                    .all(|f| !node.engine().stored_messages().contains(f)));
                node.status(0)
            }
            Ok(Request::Lie(targets)) => {
                assert_eq!(cfg.i, LIAR);
                equivocate(&signer, targets);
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
}

impl Cluster {
    fn new(interval_ms: u64, crash: bool) -> Self {
        let mut c = Self {
            processes: Vec::new(),
            configs: Vec::new(),
            root: tempfile::tempdir().unwrap(),
            interrupted: Vec::new(),
            killed_types: BTreeSet::new(),
        };
        for i in 0..6 {
            c.add(interval_ms, crash && i == 0);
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
        c.wait(0, "mesh", |s| s.connections == 4);
        c
    }

    fn add(&mut self, interval_ms: u64, crash: bool) {
        let i = self.configs.len();
        let config = Config {
            i,
            dir: self.root.path().join(i.to_string()),
            view: view(i, 1, false).encode(),
            interval_ms,
            crash,
            reconnect: vec![],
        };
        self.processes.push(Process::spawn(&config));
        self.configs.push(config);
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
                    assert!(disk.stored_coins[&1]
                        .binary
                        .iter()
                        .any(|(q, d)| *q == cob10_round && d.est == bit && d.coin == bit));
                    assert!(batch.iter().any(|f| matches!(Message::decode(f, Some(&public()[0]), &fixture).unwrap().body,
                        MessageBody::BinaryInit { cob10_round: q, round: 1, bit: b } if q == cob10_round && b == bit)));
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
    }

    fn call(&mut self, i: usize, mut command: Control) -> Status {
        loop {
            let p = &mut self.processes[i];
            if p.send(&Request::Local(command.clone())).is_ok() {
                if let Some(s) = p.recv() {
                    return s;
                }
            }
            assert!(self.configs[i].crash, "validator {i} exited unexpectedly");
            self.interrupted_commit();
            // A killed delivery can race a command on stdin. Reissue
            // idempotent commands, never deliver a committed coin twice.
            let saved = self.interrupted.last().unwrap();
            let complete = match command {
                Control::BinaryCoin(k, q, r, _) => saved.stored_coins.get(&k).is_some_and(|c| {
                    c.binary
                        .iter()
                        .any(|(question, d)| *question == q && d.round == r)
                }),
                Control::ValueCoin(k, r, _) => saved
                    .stored_coins
                    .get(&k)
                    .is_some_and(|c| c.value.iter().any(|d| d.round == r)),
                _ => false,
            };
            if complete {
                command = Control::Status(0);
            }
        }
    }

    fn all(&mut self, command: Control) {
        for i in 0..LIAR {
            self.call(i, command.clone());
        }
    }

    fn wait(&mut self, t: u64, phase: &str, done: impl Fn(&Status) -> bool) -> Vec<Status> {
        // Each accepted frame rewrites a growing snapshot even in debug builds.
        let end = Instant::now() + if t > 3 * STEP { WAIT * 3 } else { WAIT };
        loop {
            let states: Vec<_> = (0..LIAR)
                .map(|i| self.call(i, Control::Status(t)))
                .collect();
            if states.iter().all(&done) {
                return states;
            }
            if Instant::now() > end {
                for (i, s) in states.iter().enumerate() {
                    eprintln!(
                        "{i} pending={} applied={} peers={} coins={:?}/{:?} traffic={:?}",
                        s.pending,
                        s.slot_state.applied_through,
                        s.connections,
                        s.binary_coins,
                        s.value_coins,
                        s.traffic
                    );
                }
                panic!("stalled at {phase}, time {t}");
            }
            thread::sleep(Duration::from_millis(8));
        }
    }

    fn install(&mut self, first: u64, extra: bool) {
        for i in 0..LIAR {
            self.call(i, Control::InstallView(view(i, first, extra).encode()));
        }
    }

    fn run_slot(&mut self, k: u64, previous: Digest, competing: bool, skew: bool) -> Status {
        let t = if skew { (2 * k - 1) * STEP } else { k * STEP };
        if skew && k > 1 {
            self.all(Control::Tick(t - STEP));
        }
        let a = proposal(k, previous, k);
        let b = proposal(k, previous, k + 10);
        // Separate the INIT and operator-triggered ECHO transactions.
        self.call(0, Control::Propose(a.encode().unwrap()));
        self.all(Control::OperatorYes(a.encode().unwrap()));
        if competing {
            self.all(Control::OperatorYes(b.encode().unwrap()));
            self.call(1, Control::Propose(b.encode().unwrap()));
        }
        self.wait(t, "READY", |s| s.pending == 1 + usize::from(competing));
        if skew {
            self.call(2, Control::Tick(t + STEP));
            assert_eq!(
                self.call(2, Control::Tick(t - 1)).last_check,
                Some(t + STEP)
            );
            assert!(self
                .call(4, Control::Tick(t - 1))
                .last_check
                .is_none_or(|v| v < t));
            for i in [0, 1, 3, 4] {
                self.call(i, Control::Tick(t));
            }
        } else if self.configs[0].crash {
            // Let the crashing validator receive the other four CHECKs
            // first. Its own CHECK then commits both competing ACCEPTs
            // together. Otherwise a restart can let a single value win
            // before the test exercises CONT and the value coin.
            for i in 1..LIAR {
                self.call(i, Control::Tick(t));
            }
            self.wait(t, "CHECKs before crash", |s| {
                s.last_check == Some(t) || s.traffic.received.get(&4) == Some(&4)
            });
            self.call(0, Control::Tick(t));
        } else {
            self.all(Control::Tick(t));
        }
        for q in 0..=u32::from(competing) {
            self.wait(t, "binary coin", |s| s.binary_coins.contains(&(q, 0)));
            self.all(Control::BinaryCoin(k, q, 0, !competing || q == 1));
            if competing && q == 0 {
                self.wait(t, "value coin", |s| s.value_coins.contains(&0));
                self.all(Control::ValueCoin(k, 0, vec![1; 48]));
            }
        }
        let mut states = self.wait(t, "complete prefix", |s| {
            s.slot_state.applied_through == k && s.complete
        });
        let first = states.pop().unwrap();
        for s in states {
            assert_eq!(s.ratified, first.ratified);
            assert_eq!(s.slot_state, first.slot_state);
        }
        let (digest, time) = &first.ratified[&k];
        assert_eq!(*time, t);
        assert!(
            *digest == a.digest().unwrap().0 || (competing && *digest == b.digest().unwrap().0)
        );
        assert_eq!(first.slot_state.previous, *digest);
        first
    }

    fn mark_final(&mut self, status: &Status) {
        let entries = status
            .ratified
            .iter()
            .map(|(&k, (digest, time))| (k, digest.clone(), *time))
            .collect();
        let z = status.ratified.values().map(|(_, t)| *t).max().unwrap();
        self.all(Control::MarkBlockFinal(z, entries));
    }

    fn finalize_prefix(&mut self, status: &Status) -> Vec<StoredState> {
        // Every node has already demonstrated completeness from CHECKs
        // through this time. Preserve its full signed transcript for the
        // final audit even as the live nodes retire obsolete votes.
        self.mark_final(status);
        let mut logs = Vec::new();
        for config in &self.configs[..LIAR] {
            let archive = tempfile::tempdir_in(self.root.path()).unwrap();
            let name = "cobalt-v2.snapshot";
            // The store replaces this file by atomic rename. The link
            // pins one complete version while the worker keeps running.
            fs::hard_link(config.dir.join(name), archive.path().join(name)).unwrap();
            let log = load(archive.path());
            assert_eq!(log.listed_amendments.len(), status.ratified.len());
            for (&slot, (digest, time)) in &status.ratified {
                let value = log.listed_amendments[&slot];
                assert_eq!(value.amendment_digest.0.as_slice(), digest);
                assert_eq!(value.time, *time);
            }
            logs.push(log);
        }
        self.all(Control::PruneFinalized);
        logs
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

#[test]
fn six_processes_ratify_ten_slots_with_liar_competing_proposals_wrong_clocks_and_view_changes() {
    let mut c = Cluster::new(10_000, false);
    let peers = c.honest();
    c.processes[LIAR].send(&Request::Lie(peers)).unwrap();
    c.processes[LIAR].recv().unwrap();
    let mut previous = START;
    let mut archives = Vec::new();
    for k in 1..=10 {
        // COB-4(3): leave the already open slot under its original view.
        if k == 3 || k == 7 {
            c.install(k + 1, k == 3);
        }
        let status = c.run_slot(k, previous, k == 3 || k == 8, true);
        previous = Digest(status.slot_state.previous.as_slice().try_into().unwrap());
        assert_eq!(status.ratified.len(), k as usize);
        let times = status
            .ratified
            .values()
            .map(|(_, t)| *t)
            .collect::<Vec<_>>();
        assert!(times.windows(2).all(|w| w[0] < w[1]));
        if matches!(k, 3 | 6 | 8) {
            archives.push(c.finalize_prefix(&status));
        }
        eprintln!("five validators complete through slot {k}");
    }
    let mut lies = BTreeMap::<u8, BTreeSet<Digest>>::new();
    for i in 0..LIAR {
        let disk = c.stop_and_load(i);
        let mut history: Vec<_> = archives.iter().map(|logs| &logs[i]).collect();
        history.push(&disk);
        check_history(i, &history);
        assert_eq!(disk.views.len(), 3);
        for f in &history[0].stored_frames {
            if let Ok(m) = Message::decode(f, Some(&public()[LIAR]), &fixture) {
                lies.entry(m.body.type_code())
                    .or_default()
                    .insert(m.digest().unwrap());
            }
        }
    }
    c.processes[LIAR].stop();
    for t in [1, 4, 7, 12] {
        assert_eq!(lies[&t].len(), 2);
    }
}

#[test]
fn six_processes_kill_between_every_disk_write_and_send_never_contradicts() {
    let mut c = Cluster::new(2_000, true);
    let result = c.run_slot(1, START, true, false);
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
        loop {
            let state = self.call(i, Control::Status(0));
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

#[test]
fn newcomer_seventh_process_catches_up_from_pruned_proofs_alone() {
    let mut c = Cluster::new(800, false);
    let one = c.run_slot(1, START, true, false);
    c.install(3, true);
    let two = c.run_slot(
        2,
        Digest(one.slot_state.previous.try_into().unwrap()),
        false,
        false,
    );
    let three = c.run_slot(
        3,
        Digest(two.slot_state.previous.try_into().unwrap()),
        false,
        false,
    );
    c.mark_final(&three);
    c.all(Control::PruneFinalized);
    let before = c.call(0, Control::Status(3 * STEP)).traffic.sync_answers;
    c.add(300, false);
    let empty = c.call(6, Control::Status(0));
    assert_eq!(empty.known_keys, 1);
    assert!(empty.ratified.is_empty());
    let addr = c.processes[0].addr;
    c.call(6, Control::Connect(addr, None));
    let status = c.catch_up(6, &three);
    assert_eq!(status.traffic.charge_drops, 0);
    for kind in [22, 24, 26] {
        assert!(status.traffic.sent[&kind] > 0);
    }
    for kind in [23, 27, 31] {
        assert!(status.traffic.received[&kind] > 0);
    }
    let after = c.call(0, Control::Status(3 * STEP)).traffic.sync_answers;
    let sent: BTreeSet<_> = after
        .iter()
        .filter_map(|(&k, &v)| (v > before.get(&k).copied().unwrap_or(0)).then_some(k))
        .collect();
    assert_eq!(sent, BTreeSet::from([5, 8, 12, 31]));
    let newcomer = c.stop_and_load(6);
    check_history(6, &[&newcomer]);
    for k in 1..=3 {
        let mut proof = BTreeSet::new();
        for frame in &newcomer.stored_frames {
            if let Ok(msg) = Message::decode(frame, Some(&public()[6]), &fixture) {
                if msg.slot == k {
                    match msg.body {
                        MessageBody::Accept { .. } => {
                            proof.insert((5, 0));
                        }
                        MessageBody::ValueFinish { round, .. } => {
                            proof.insert((8, round));
                        }
                        MessageBody::BinaryFinish { cob10_round, .. } => {
                            proof.insert((12, cob10_round));
                        }
                        _ => {}
                    }
                }
            }
        }
        let r = u32::from(k == 1);
        assert!(proof.contains(&(5, 0)) && proof.contains(&(8, r)));
        for q in 0..=r {
            assert!(proof.contains(&(12, q)));
        }
    }
    c.processes[6] = Process::spawn(&c.configs[6]);
    let reloaded = c.call(6, Control::Status(0));
    assert_eq!(reloaded.ratified, three.ratified);
    assert_eq!(reloaded.slot_state, three.slot_state);
    c.processes[6].stop();
    c.processes[5].stop();
    for i in 0..LIAR {
        let disk = c.stop_and_load(i);
        assert!(!disk.known_keys.contains_key(&id(6)));
        assert_eq!(
            disk.pruned_slots,
            BTreeMap::from([1, 2, 3].map(|k| (k, (disk.listed_amendments[&k], u32::from(k == 1)))))
        );
        assert!(disk.stored_coins.is_empty());
        assert_eq!(disk.pruned_checks_through, Some(3 * STEP));
        assert_eq!(disk.views.len(), 2);
        assert!(disk
            .stored_frames
            .iter()
            .all(|f| matches!(f[4 + chain().encode().len() + 40], 5 | 8 | 12)));
    }
}

#[test]
fn liar_tcp_flood_disconnects_liar_without_holding_up_honest_processes() {
    let mut c = Cluster::new(10_000, false);
    let peers = c.honest();
    c.processes[LIAR].send(&Request::Flood(peers)).unwrap();
    let first = c.run_slot(1, START, false, false);
    c.processes[LIAR].recv().unwrap();
    c.wait(STEP, "isolated flood", |s| {
        s.connections == 4 && s.traffic.charge_drops == 3
    });
    let second = c.run_slot(
        2,
        Digest(first.slot_state.previous.try_into().unwrap()),
        false,
        false,
    );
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
