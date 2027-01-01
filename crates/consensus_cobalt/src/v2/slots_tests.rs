use super::binary::{BinaryEngine, BinaryMessage, BitSet};
use super::broadcast::{Ballot, BroadcastEngine};
use super::slots::*;
use super::tests::{chain, frame, read, six, subset, uniform, view, Schedule};
use super::value::ValueEngine;
use super::wire::{
    Amendment, AmendmentBody, BridgeKey, CoinKey, Digest, Error, Message, MessageBody, ParsedFrame,
    TrustView, ValidatorAction, ValidatorKeys, Value,
};
use postfiat_crypto_provider::{signature, SignatureScheme::MlDsa87, ML_DSA_87_SIGNATURE_BYTES};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use MessageBody::*;

const START: Digest = Digest([7; 48]);
pub(super) const LIAR: usize = 5;
const STEP: u64 = CHECK_INTERVAL_MS;

fn coin_key(i: u8) -> CoinKey {
    let mut bytes = [i; 96];
    bytes[0] = 0x80;
    CoinKey::new(bytes, &|_| true).unwrap()
}

fn genesis() -> GenesisConfig {
    GenesisConfig {
        start_digest: START,
        first_time: STEP,
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
        initial_validators: (0..2)
            .map(|i| {
                (
                    six().ids[i],
                    ValidatorKeys::new(six().public[i + 2], [i as u8 + 1; 64]),
                )
            })
            .collect(),
        initial_coin_subsets: BTreeMap::from([
            (coin_key(0), vec![subset(&six().ids, 1, 5)]),
            (coin_key(1), vec![subset(&six().ids, 1, 5)]),
        ]),
        initial_coin_keys: BTreeSet::from([
            (six().ids[0], coin_key(0)),
            (six().ids[1], coin_key(1)),
        ]),
        catalog: RuleCatalog {
            switches: BTreeMap::from([("upgrade".into(), false)]),
            settings: BTreeMap::from([
                (
                    "fee".into(),
                    SettingRule {
                        initial: 0,
                        min: 0,
                        max: 100,
                        required_switch: None,
                        widened: Some(("upgrade".into(), 0, 200)),
                    },
                ),
                (
                    "capacity".into(),
                    SettingRule {
                        initial: 2,
                        min: 1,
                        max: 10,
                        required_switch: Some("upgrade".into()),
                        widened: None,
                    },
                ),
            ]),
        },
    }
}

fn node(i: usize, v: TrustView) -> SlotsEngine<'static> {
    SlotsEngine::new(v, &six().keys[i], &six().public, genesis(), &|_| true).unwrap()
}

fn change(slot: u64, previous: Digest, body: AmendmentBody) -> Amendment {
    Amendment {
        slot,
        previous,
        chain: chain(),
        body,
    }
}

fn fee(k: u64, prev: Digest, value: u64) -> Amendment {
    change(
        k,
        prev,
        AmendmentBody::Setting {
            name: "fee".into(),
            value,
        },
    )
}

fn val(a: &Amendment, time: u64) -> Value {
    Value {
        amendment_digest: a.digest().unwrap(),
        time,
    }
}

fn check(time: u64, pairs: &[(u64, Digest)]) -> MessageBody {
    Check {
        time,
        pairs: pairs.to_vec(),
    }
}

fn accept(v: Value) -> MessageBody {
    Accept {
        amendment_digest: v.amendment_digest,
        time: v.time,
    }
}

fn finish(bit: bool) -> MessageBody {
    BinaryMessage::Finish { bit }.into_body(0)
}

fn parse(bytes: &[u8]) -> Result<Message, Error> {
    Ok(ParsedFrame::parse(bytes, &|_| true)?.message)
}

fn restore(i: usize, stored: &StoredState) -> Result<(SlotsEngine<'static>, Vec<Outbound>), Error> {
    SlotsEngine::from_stored_state(genesis(), &six().keys[i], &six().public, stored, &|_| true)
}

fn shuffle<T>(list: &mut [T], schedule: &mut Schedule) {
    for i in (1..list.len()).rev() {
        list.swap(i, schedule.next() % (i + 1));
    }
}

fn restart(n: &mut SlotsEngine<'static>, i: usize, schedule: &mut Schedule) -> Vec<Outbound> {
    let mut stored = n.stored_state();
    shuffle(&mut stored.stored_frames, schedule);
    shuffle(&mut stored.operator_yeses, schedule);
    for coins in stored.stored_coins.values_mut() {
        shuffle(&mut coins.binary, schedule);
        shuffle(&mut coins.value, schedule);
    }
    let (recovered, out) = restore(i, &stored).unwrap();
    assert_eq!(recovered.ratified(), n.ratified());
    assert_eq!(recovered.pending(), n.pending());
    let snapshot = recovered.stored_state();
    assert_eq!(
        snapshot.slots_with_valid_value,
        stored.slots_with_valid_value
    );
    assert_eq!(snapshot.used_through, stored.used_through);
    assert_eq!(recovered.last_check_t(), n.last_check_t());
    assert_eq!(recovered.slot_state(), n.slot_state());
    assert_eq!(snapshot.stored_coins, stored.stored_coins);
    assert_eq!(snapshot.stored_frames, stored.stored_frames);
    assert!(out
        .iter()
        .all(|o| matches!(parse(&o.frame).unwrap().body, GetAmendment(_))));
    *n = recovered;
    out
}

// Five honest senders. Node five also consumes the honest transcript so
// that we can check all six local results. Only its injected lies go out.
pub(super) struct Network {
    pub(super) nodes: Vec<SlotsEngine<'static>>,
    pub(super) queue: VecDeque<(usize, Vec<u8>)>,
    delivery: Option<Schedule>,
    sent: BTreeSet<(usize, Digest)>,
    schedule: Schedule,
}

impl Network {
    pub(super) fn new() -> Self {
        Self {
            nodes: (0..6).map(|i| node(i, uniform(i))).collect(),
            queue: VecDeque::new(),
            delivery: None,
            sent: BTreeSet::new(),
            schedule: Schedule(925),
        }
    }

    pub(super) fn send(&mut self, source: usize, out: Vec<Outbound>) {
        for o in out {
            let m = parse(&o.frame).unwrap();
            assert_eq!(m.sender, six().ids[source]);
            if o.recipient.is_none() {
                assert!(
                    self.sent.insert((source, m.digest().unwrap())),
                    "duplicate send {m:?}"
                );
            }
            if source == LIAR {
                continue;
            }
            for (i, &id) in six().ids.iter().enumerate() {
                if i != source && o.recipient.is_none_or(|recipient| recipient == id) {
                    self.queue.push_back((i, o.frame.clone()));
                }
            }
        }
    }

    fn deliver_one(&mut self) {
        let (i, bytes) = match &mut self.delivery {
            Some(order) => self.queue.swap_remove_back(order.next() % self.queue.len()),
            None => self.queue.pop_front(),
        }
        .unwrap();
        let out = self.nodes[i].receive(&bytes).unwrap();
        self.send(i, out);
    }

    pub(super) fn drain(&mut self) {
        while !self.queue.is_empty() {
            self.deliver_one();
        }
    }

    fn crash(&mut self, i: usize) {
        let out = restart(&mut self.nodes[i], i, &mut self.schedule);
        self.send(i, out);
    }

    pub(super) fn lie(&mut self, recipient: usize, k: u64, body: MessageBody) {
        let out = self.nodes[recipient]
            .receive(&frame(LIAR, k, body))
            .unwrap();
        self.send(recipient, out);
    }

    pub(super) fn propose(&mut self, proposer: usize, a: &Amendment) {
        for n in &mut self.nodes {
            assert!(n.operator_yes(a.clone()).unwrap().is_empty());
        }
        let out = self.nodes[proposer].propose(a.clone()).unwrap();
        assert_eq!(codes(&out), [1, 2]);
        self.send(proposer, out);
    }

    pub(super) fn tick(&mut self, i: usize, now: u64) {
        let out = self.nodes[i].tick(now).unwrap();
        self.send(i, out);
    }

    pub(super) fn settle(&mut self, k: u64, competing: bool, crash: bool) {
        self.drain();
        for _ in 0..12 {
            if self.nodes.iter().all(|n| n.ratified().contains_key(&k)) {
                return;
            }
            for i in 0..6 {
                for (r, b) in self.nodes[i].awaiting_binary_coins(k) {
                    let out = self.nodes[i]
                        .deliver_binary_coin(k, r, b, r > 0 || !competing)
                        .unwrap();
                    self.send(i, out);
                }
                for r in self.nodes[i].awaiting_value_coins(k) {
                    let out = self.nodes[i]
                        .deliver_value_coin(k, r, [r as u8 + 1; 48])
                        .unwrap();
                    self.send(i, out);
                    if crash && i == 3 {
                        self.crash(i);
                    }
                }
            }
            self.drain();
        }
        panic!("slot {k} stalled");
    }
}

#[test]
fn slots_example_lean_all_ratify_and_liar_fails() {
    let mut net = Network::new();
    let good = fee(1, START, 1);
    let evil = fee(1, START, 2);
    let x = val(&good, STEP);
    let y = val(&evil, STEP);
    let proposer = six().ids[LIAR];
    let amendment_digest = y.amendment_digest;
    let mut values = vec![x, y];
    values.sort();
    for (i, k, body) in [
        (0, 1, Init(evil.clone())),
        (1, 1, Init(evil.clone())),
        (
            0,
            1,
            Ready {
                proposer,
                amendment_digest,
            },
        ),
        (
            2,
            1,
            Echo {
                proposer,
                amendment_digest,
            },
        ),
        (0, 0, check(STEP, &[(1, amendment_digest)])),
        (1, 0, check(STEP, &[])),
        (
            2,
            0,
            check(STEP, &[(1, x.amendment_digest), (8, amendment_digest)]),
        ),
        (0, 1, accept(y)),
        (1, 1, accept(val(&good, 2 * STEP))),
        (0, 1, ValueElect { round: 0, value: y }),
        (1, 1, ValueElect { round: 0, value: x }),
        (0, 1, ValueFinish { round: 0, value: y }),
        (0, 1, ValueFinish { round: 0, value: x }),
        (3, 1, ValueCont { round: 0, values }),
        (
            0,
            1,
            BinaryMessage::Init {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ),
        (
            1,
            1,
            BinaryMessage::Init {
                round: 0,
                bit: true,
            }
            .into_body(0),
        ),
        (
            0,
            1,
            BinaryMessage::Aux {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ),
        (
            1,
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Both,
            }
            .into_body(0),
        ),
        (0, 1, finish(false)),
        (1, 1, finish(true)),
    ] {
        net.lie(i, k, body);
    }
    net.propose(0, &good);
    net.drain();
    for i in 0..6 {
        assert_eq!(
            net.nodes[i].pending(),
            &BTreeSet::from([(1, x.amendment_digest)])
        );
        net.tick(i, STEP);
    }
    net.settle(1, false, false);
    for n in &net.nodes {
        assert!(n.pending().is_empty());
        assert_eq!(n.ratified(), &BTreeMap::from([(1, x)]));
        assert!(n.is_complete_up_to(STEP));
        assert!(!n.is_valid(1, y));
    }
}

#[test]
fn issue_925_changing_one_order_times_rise_nothing_missing_ten_slots_with_crashes() {
    let mut net = Network::new();
    let mut history = BTreeMap::new();
    let mut previous = START;
    for k in 1..=10 {
        let t = (3 * k - 2) * STEP;
        // Keep the common subset, with a second subset in alternating views.
        if k == 2 || k == 6 {
            for (i, n) in net.nodes.iter_mut().enumerate() {
                let mut subsets = vec![subset(&six().ids, 1, 5)];
                if k == 2 {
                    subsets.push(subset(&six().ids[..5], 1, 4));
                }
                n.install_view(
                    TrustView::new(chain(), six().ids[i], k + 4, k + 1, subsets).unwrap(),
                )
                .unwrap();
            }
        }
        for i in 0..6 {
            net.tick(i, t - STEP);
        }
        net.drain();
        let a = fee(k, previous, k);
        let b = fee(k, previous, k + 10);
        let evil = fee(k, previous, k + 50);
        let y = val(&evil, t);
        let x = val(&a, t);
        let competing = k == 3 || k == 8;
        for i in 0..5 {
            net.lie(i, k, Init(evil.clone()));
            net.lie(i, k, Init(b.clone()));
            net.lie(i, 0, check(t, &[(k, y.amendment_digest)]));
            net.lie(i, 0, check(t, &[]));
            net.lie(i, k, accept(y));
            net.lie(i, k, accept(val(&evil, t + STEP)));
            net.lie(i, k, ValueElect { round: 0, value: y });
            net.lie(i, k, ValueElect { round: 0, value: x });
            net.lie(i, k, finish(i % 2 == 0));
            net.lie(i, k, finish(i % 2 != 0));
        }
        net.propose(0, &a);
        if competing {
            // The liar's second proposal already reached the voters.
            for i in 0..6 {
                let out = net.nodes[i].operator_yes(b.clone()).unwrap();
                net.send(i, out);
            }
            let out = net.nodes[1].propose(b.clone()).unwrap();
            net.send(1, out);
        }
        if k == 2 {
            net.crash(0);
        }
        net.drain();
        for n in &net.nodes {
            assert_eq!(n.pending().len(), if competing { 2 } else { 1 });
            assert!(!n.is_complete_up_to(t));
        }
        // One jumps forward, then backwards. The slowest misses the
        // boundary until all the others have already sent their CHECK.
        net.tick(2, t + STEP);
        assert!(net.nodes[2].tick(t - 10_000).unwrap().is_empty());
        net.tick(4, t - 1);
        for i in [0, 1, 3, 5] {
            net.tick(i, t);
        }
        net.drain();
        if k == 4 {
            net.crash(2);
        }
        net.tick(4, t);
        net.settle(k, competing, k == 3);
        let chosen = net.nodes[0].ratified()[&k];
        assert_eq!(chosen.time, t);
        assert!(chosen == x || (competing && chosen == val(&b, t)));
        if competing {
            assert!(net.nodes[0].stored_coins()[&k]
                .value
                .iter()
                .any(|d| d.round == 0));
        }
        history.insert(k, chosen);
        previous = chosen.amendment_digest;
        for n in &net.nodes {
            assert_eq!(n.ratified(), &history);
            assert!(n.is_complete_up_to(t));
            assert!(n.pending().is_empty());
            assert_eq!(n.slot_state().applied_through, k);
            assert_eq!(n.slot_state().previous, previous);
            assert_eq!(
                n.view_for_slot(k).subsets().len(),
                if (3..7).contains(&k) { 2 } else { 1 }
            );
        }
        if k == 7 || k == 10 {
            net.crash(if k == 7 { 1 } else { 4 });
        }
    }
    assert!(history
        .values()
        .map(|v| v.time)
        .collect::<Vec<_>>()
        .windows(2)
        .all(|w| w[0] < w[1]));
}

#[test]
fn changing_views_random_delivery_with_liar_wrong_clocks_restarts_and_observer() {
    // All six share a sound subset. Their other subsets differ, and
    // validator 4 observes every slot without ever counting its own vote.
    let ids = &six().ids;
    let views = |i: usize, first_slot: u64| {
        let extra = match (first_slot, i) {
            (1, _) => ids
                .iter()
                .copied()
                .filter(|id| *id != ids[i])
                .collect::<Vec<_>>(),
            (_, 4) => vec![ids[0], ids[1], ids[2], ids[5]],
            (_, 5) => ids.clone(),
            _ => ids
                .iter()
                .copied()
                .filter(|id| *id != ids[(i + 1) % 4])
                .collect(),
        };
        TrustView::new(
            chain(),
            ids[i],
            first_slot,
            first_slot,
            vec![
                subset(&ids[..4], 1, 3),
                subset(&extra, 1, extra.len() as u16 - 1),
            ],
        )
        .unwrap()
    };
    let mut net = Network {
        nodes: (0..6).map(|i| node(i, views(i, 1))).collect(),
        delivery: Some(Schedule(0x930_0416)),
        ..Network::new()
    };
    let mut history = BTreeMap::new();
    let mut prev = START;
    for k in 1..=4 {
        // Two validators switch at each of slots 2, 3 and 4, with
        // installation interleaved with traffic for the preceding slot.
        let t = (3 * k - 1) * STEP;
        for i in 0..6 {
            net.tick(i, t - STEP);
        }
        net.drain();
        let a = fee(k, prev, k);
        let b = fee(k, prev, k + 10);
        let lie = val(&fee(k, prev, k + 50), t);
        for i in 0..LIAR {
            net.lie(i, 0, check(t, &[(k, lie.amendment_digest)]));
            net.lie(i, 0, check(t, &[]));
            net.lie(i, k, accept(lie));
            net.lie(
                i,
                k,
                ValueElect {
                    round: 0,
                    value: lie,
                },
            );
        }
        net.propose(0, &a);
        net.propose(1, &b);
        for i in 0..6 {
            net.deliver_one();
            if k == 1 + i as u64 % 3 {
                let out = net.nodes[i].install_view(views(i, k + 1)).unwrap();
                net.send(i, out);
            }
        }
        net.crash(k as usize);
        net.drain();
        assert!(net.nodes.iter().all(|n| n.pending().len() == 2));
        net.tick(2, t + STEP);
        assert!(net.nodes[2].tick(t - 1).unwrap().is_empty());
        net.tick(3, t - 1);
        for i in [0, 1, 4, 5] {
            net.tick(i, t);
        }
        for _ in 0..10 {
            net.deliver_one();
        }
        net.crash(4);
        net.tick(3, t);
        net.settle(k, true, k == 2);
        let chosen = net.nodes[0].ratified()[&k];
        assert!([val(&a, t), val(&b, t)].contains(&chosen));
        prev = chosen.amendment_digest;
        history.insert(k, chosen);
        for (i, n) in net.nodes.iter().enumerate() {
            let switch_at = 2 + i as u64 % 3;
            assert_eq!(
                n.view_for_slot(k),
                &views(i, if k >= switch_at { switch_at } else { 1 })
            );
            assert_eq!(n.ratified(), &history);
            assert_eq!(n.slot_state().applied_through, k);
            assert!(n.is_complete_up_to(t));
            assert!(!n.is_valid(k, lie));
        }
        assert!(!net.nodes[4].view_for_slot(k).trusts(ids[4]));
    }
}

#[test]
fn cob_15_same_digest_at_two_valid_times_agrees_on_one_exact_value() {
    let mut net = Network::new();
    let a = fee(1, START, 7);
    net.propose(0, &a);
    net.drain();
    // Both CHECKs leave before a single ACCEPT can arrive.
    for i in 0..6 {
        net.tick(i, 2 * STEP);
    }
    net.drain();
    let candidates = [val(&a, STEP), val(&a, 2 * STEP)];
    for n in &net.nodes {
        assert!(candidates.iter().all(|&v| n.is_valid(1, v)));
    }
    net.settle(1, true, false);
    let chosen = net.nodes[0].ratified()[&1];
    assert!(candidates.contains(&chosen));
    for n in &net.nodes {
        assert_eq!(n.ratified()[&1], chosen);
    }
}

#[test]
fn slots_are_pure() {
    let code: String = include_str!("slots.rs").split_whitespace().collect();
    for forbidden in ["std::fs", "std::net", "SystemTime", "Instant", "tokio"] {
        assert!(!code.contains(forbidden));
    }
}

#[test]
fn appendix_a_check_accept_and_round_zero_proof() {
    let d = Digest([8; 48]);
    let t = 2 * STEP; // 30_000 ms == 0x7530
    let slot = 0x0102_0304_0506_0708;
    let value = Value {
        amendment_digest: d,
        time: t,
    };
    let pos = 4 + chain().encode().len() + 32 + 8;
    let binary = frame(0, slot, finish(true));
    let result = frame(0, slot, ValueFinish { round: 0, value });
    let a = frame(0, slot, accept(value));
    assert_eq!(a.len() + binary.len() + result.len() - 3 * 4, 14_342);
    assert_eq!(
        &a[pos + 1..a.len() - ML_DSA_87_SIGNATURE_BYTES],
        &value.encode()
    );
    let single = frame(0, 0, check(t, &[(slot, d)]));
    assert_eq!(
        &single[pos..pos + 11],
        &[4, 0, 0, 0, 0, 0, 0, 0x75, 0x30, 0, 1]
    );
    assert_eq!(&single[pos + 11..pos + 19], &slot.to_be_bytes());
    assert_eq!(&single[pos + 19..pos + 67], &d.0);
    for (k, body, length) in [
        (0, check(t, &[]), 4749),
        (0, check(t, &[(slot, d)]), 4805),
        (slot, accept(value), 4795),
    ] {
        let bytes = frame(0, k, body.clone());
        assert_eq!(bytes.len() - 4, length);
        assert_eq!(&bytes[..4], &(length as u32).to_be_bytes());
        assert_eq!(read(0, &bytes).body, body);
        let mut wrong = bytes.clone();
        wrong[pos - 8..pos].copy_from_slice(&u64::from(k == 0).to_be_bytes());
        assert_eq!(parse(&wrong), Err(Error::WrongSlot));
        let offset = pos + 1 + if k == 0 { 0 } else { 48 };
        for time in [0u64, 15, STEP - 1, STEP + 1] {
            let mut wrong = bytes.clone();
            wrong[offset..offset + 8].copy_from_slice(&time.to_be_bytes());
            assert_eq!(parse(&wrong), Err(Error::InvalidTime));
        }
        for reserved in [14, 17, 18, 19, 28, 29, 30] {
            let mut bad = bytes.clone();
            bad[pos] = reserved;
            assert_eq!(parse(&bad), Err(Error::UnsupportedType(reserved)));
        }
    }
    let high = Digest([9; 48]);
    let pairs = [(1, d), (1, high), (2, d)];
    let ordered = frame(0, 0, check(STEP, &pairs));
    assert_eq!(read(0, &ordered).body, check(STEP, &pairs));
    for (index, pair, error) in [
        (0, (0, d), Error::WrongSlot),
        (1, (1, d), Error::InvalidValueSet),
        (0, (2, high), Error::InvalidValueSet),
        (1, (1, Digest([0; 48])), Error::InvalidValueSet),
    ] {
        let mut invalid = pairs;
        invalid[index] = pair;
        let mut msg = read(0, &ordered);
        msg.body = check(STEP, &invalid);
        assert_eq!(msg.payload(), Err(error.clone()));
        let mut bad = ordered.clone();
        let field = pos + 11 + 56 * index;
        bad[field..field + 8].copy_from_slice(&pair.0.to_be_bytes());
        bad[field + 8..field + 56].copy_from_slice(&pair.1 .0);
        assert_eq!(parse(&bad), Err(error));
    }
    let mut msg = read(0, &single);
    msg.body = check(STEP, &vec![(1, d); 65536]);
    assert_eq!(msg.payload(), Err(Error::Length));
    let mut truncated = single.clone();
    truncated[pos + 9..pos + 11].copy_from_slice(&u16::MAX.to_be_bytes());
    assert_eq!(parse(&truncated), Err(Error::Length));
    truncated[pos + 9..pos + 11].fill(0);
    assert_eq!(parse(&truncated), Err(Error::TrailingBytes));
}

#[test]
fn fixed_engines_reject_timestamps_before_key_lookup() {
    let mut broadcast = BroadcastEngine::new(uniform(0), &six().keys[0], &[], &|_| true).unwrap();
    let mut binary = BinaryEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    let mut value = ValueEngine::new(uniform(0), &six().keys[0], &[]).unwrap();
    for (k, body) in [
        (0, check(STEP, &[])),
        (1, accept(val(&fee(1, START, 1), STEP))),
    ] {
        let rejected = Err(Error::UnsupportedType(body.type_code()));
        let bytes = frame(1, k, body);
        assert_eq!(broadcast.receive(&bytes), rejected);
        assert_eq!(binary.receive(&bytes), rejected);
        assert_eq!(value.receive(&bytes), rejected);
    }
}

fn solo() -> SlotsEngine<'static> {
    node(0, view(six().ids[0], vec![subset(&six().ids[..1], 0, 1)]))
}

fn ratify_solo(n: &mut SlotsEngine<'_>, a: &Amendment) {
    let k = a.slot;
    let time = k * STEP;
    assert_eq!(codes(&n.propose(a.clone()).unwrap()), [1]);
    assert_eq!(codes(&n.operator_yes(a.clone()).unwrap()), [2, 3]);
    assert!(n.supports(a));
    assert_eq!(codes(&n.tick(time).unwrap()), [4, 5, 7, 8, 10, 11, 13]);
    assert_eq!(n.awaiting_binary_coins(k), [(0, 0)]);
    assert_eq!(codes(&n.deliver_binary_coin(k, 0, 0, true).unwrap()), [12]);
    assert_eq!(n.ratified()[&k], val(a, time));
}

// A complete proof delivered backwards, without proposal, ECHO, READY,
// CHECK, ELECT, any local operator approval, or any local coin.
pub(super) fn proof(n: &mut SlotsEngine<'_>, k: u64, v: Value) -> Vec<Outbound> {
    let mut sends = Vec::new();
    for body in [ValueFinish { round: 0, value: v }, finish(true), accept(v)] {
        for i in 1..=4 {
            sends.extend(n.receive(&frame(i, k, body.clone())).unwrap());
        }
    }
    sends
}

#[test]
fn cob_9_b_both_coins_wait_for_the_ratified_predecessors_text() {
    let ids = &six().ids;
    let mut n = node(0, view(ids[0], vec![subset(&ids[1..2], 0, 1)]));
    let a = change(
        1,
        START,
        AmendmentBody::RemoveCoinKey {
            dealer: ids[1],
            key: coin_key(1),
        },
    );
    proof(&mut n, 1, val(&a, STEP));
    assert_eq!(n.lowest_unratified_slot(), 2);
    assert_eq!(n.slot_state().applied_through, 0);
    let b = fee(2, a.digest().unwrap(), 3);
    let values = vec![val(&b, 2 * STEP), val(&b, 3 * STEP)];
    for body in [
        accept(values[0]),
        accept(values[1]),
        ValueCont { round: 0, values },
        BinaryMessage::Init {
            round: 0,
            bit: false,
        }
        .into_body(0),
        BinaryMessage::Aux {
            round: 0,
            bit: false,
        }
        .into_body(0),
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::Zero,
        }
        .into_body(0),
    ] {
        n.receive(&frame(1, 2, body)).unwrap();
    }
    // Both runs really reach their coin steps. Only COB-9 (b) blocks delivery.
    assert_eq!(n.value_run(2).unwrap().awaiting_binary_coins(), [(0, 0)]);
    assert!(n.awaiting_binary_coins(2).is_empty());
    assert_eq!(
        n.deliver_binary_coin(2, 0, 0, false),
        Err(Error::UnexpectedCoin)
    );
    n.receive(&frame(1, 2, finish(false))).unwrap();
    assert_eq!(n.value_run(2).unwrap().awaiting_value_coins(), [0]);
    assert!(n.awaiting_value_coins(2).is_empty());
    assert_eq!(
        n.deliver_value_coin(2, 0, [3; 48]),
        Err(Error::UnexpectedCoin)
    );
    assert!(n.stored_coins().is_empty());
    n.receive(&frame(1, 0, Amendment(a))).unwrap();
    assert_eq!(n.slot_state().applied_through, 1);
    assert_eq!(n.slot_state().coin_keys.len(), 1);
    assert_eq!(n.awaiting_value_coins(2), [0]);
    n.deliver_value_coin(2, 0, [3; 48]).unwrap();
}

#[test]
fn cob_11_initial_state_and_catalog_validation() {
    let init = |g| SlotsEngine::new(uniform(0), &six().keys[0], &six().public, g, &|_| true);
    for time in [0, 1, 15, STEP + 1] {
        assert!(matches!(
            init(GenesisConfig {
                first_time: time,
                ..genesis()
            }),
            Err(Error::InvalidTime)
        ));
    }
    let invalid: [fn(&mut GenesisConfig); 9] = [
        |g| g.initial_validators.clear(),
        |g| {
            g.initial_validators
                .insert(six().ids[1], ValidatorKeys::new(six().public[2], [9; 64]));
        },
        |g| {
            g.initial_validators
                .insert(six().ids[1], ValidatorKeys::new(six().public[4], [1; 64]));
        },
        |g| g.initial_coin_keys.clear(),
        |g| {
            g.initial_coin_keys.insert((six().ids[1], coin_key(0)));
        },
        |g| g.catalog.settings.get_mut("fee").unwrap().min = 101,
        |g| g.catalog.settings.get_mut("fee").unwrap().widened = Some(("upgrade".into(), 0, 1)),
        |g| g.catalog.settings.get_mut("fee").unwrap().required_switch = Some("bad".into()),
        |g| g.catalog.settings.get_mut("capacity").unwrap().initial = 11,
    ];
    for bad in invalid {
        let mut g = genesis();
        bad(&mut g);
        assert!(matches!(init(g), Err(Error::InvalidGenesis)));
    }
    assert!(matches!(
        SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            genesis(),
            &|_| false
        ),
        Err(Error::InvalidKey)
    ));
}

#[test]
fn cob_11_cob_13_judge_on_ratified_prefix_only() {
    let mut n = solo();
    let switch = |name: &str, enabled| AmendmentBody::RuleSwitch {
        name: name.into(),
        enabled,
    };
    let setting = |name: &str, value| AmendmentBody::Setting {
        name: name.into(),
        value,
    };
    for a in [
        fee(2, START, 1),
        fee(1, Digest([0; 48]), 1),
        fee(1, START, 0),
        fee(1, START, 101),
        change(1, START, switch("upgrade", false)),
        change(1, START, switch("unknown", true)),
        change(1, START, setting("unknown", 2)),
        change(1, START, setting("capacity", 5)),
    ] {
        assert!(!n.eligible(&a));
        assert!(n.operator_yes(a.clone()).unwrap().is_empty());
        assert_eq!(codes(&n.propose(a.clone()).unwrap()), [1]);
        assert!(!n.supports(&a));
    }
    let first = change(1, START, switch("upgrade", true));
    ratify_solo(&mut n, &first);
    let prev = first.digest().unwrap();
    assert!(!n.eligible(&change(2, prev, switch("upgrade", true))));
    assert!(n.eligible(&change(2, prev, setting("capacity", 5))));
    assert!(!n.eligible(&change(2, prev, setting("capacity", 2))));
    assert!(!n.eligible(&fee(2, prev, 201)));
    let second = fee(2, prev, 200);
    ratify_solo(&mut n, &second);
    assert_eq!(n.slot_state().settings["fee"], 200);
    assert!(!n.eligible(&fee(3, second.digest().unwrap(), 200)));
    let prev = second.digest().unwrap();
    assert!(n.eligible(&fee(3, prev, 150)));
    let disable = change(3, prev, switch("upgrade", false));
    ratify_solo(&mut n, &disable);
    let prev = disable.digest().unwrap();
    assert!(n.eligible(&fee(4, prev, 100)));
    assert!(!n.eligible(&fee(4, prev, 101)));
    assert!(!n.eligible(&fee(4, prev, 150)));
    assert!(!n.eligible(&change(4, prev, setting("capacity", 5))));
    assert!(restart(&mut n, 0, &mut Schedule(2)).is_empty());
}

#[test]
fn cob_11_committee_and_coin_book_never_support_removing_the_last_member() {
    use ValidatorAction::*;
    let mut n = solo();
    let pk = |i: usize| Box::new(six().public[i]);
    let bk = |b: u8| -> BridgeKey { [b; 64] };
    let add = |i: usize, b: u8| Add {
        block_key: pk(i),
        bridge_key: bk(b),
    };
    let replace = |i: usize, b: u8| Replace {
        block_key: pk(i),
        bridge_key: bk(b),
    };
    let validator = |i: usize, action| AmendmentBody::Validator {
        id: six().ids[i],
        action,
    };
    let removal = |i: usize, key| AmendmentBody::RemoveCoinKey {
        dealer: six().ids[i],
        key: coin_key(key),
    };
    let refuse = |n: &mut SlotsEngine<'_>, a: Amendment| {
        assert!(!n.eligible(&a));
        assert!(n.operator_yes(a.clone()).unwrap().is_empty());
        assert!(!n.supports(&a));
        assert_eq!(codes(&n.propose(a).unwrap()), [1]);
    };
    // Initial validators: ids[0] -> (pk(2), bk(1)), ids[1] -> (pk(3), bk(2)).
    // Zero bridge keys are invalid on the wire and rejected by both eligible and propose.
    for body in [validator(4, add(1, 0)), validator(0, replace(4, 0))] {
        let a = change(1, START, body);
        assert!(!n.eligible(&a));
        assert_eq!(n.propose(a), Err(Error::InvalidKey));
    }
    for body in [
        validator(0, add(1, 9)),     // already listed
        validator(4, add(2, 9)),     // duplicate block key
        validator(4, add(3, 9)),     // duplicate block key
        validator(4, add(1, 1)),     // duplicate bridge key
        validator(0, replace(2, 1)), // no-op replace (neither key changed)
        validator(0, replace(3, 9)), // another validator's block key
        validator(0, replace(4, 2)), // another validator's bridge key
        validator(3, replace(4, 9)), // not listed
        validator(2, Remove),        // not listed
        removal(1, 0),
        removal(0, 4),
    ] {
        refuse(&mut n, change(1, START, body));
    }
    // Replacing ONLY block key or ONLY bridge key is allowed (at least one changes).
    assert!(n.eligible(&change(1, START, validator(0, replace(4, 1)))));
    assert!(n.eligible(&change(1, START, validator(0, replace(2, 9)))));
    assert!(n.eligible(&change(1, START, validator(4, add(0, 9)))));
    let first = change(1, START, validator(0, replace(4, 1)));
    ratify_solo(&mut n, &first);
    assert_eq!(
        n.slot_state().validators[&six().ids[0]],
        ValidatorKeys::new(six().public[4], bk(1))
    );
    // Once pk(2) is no longer held by any active validator, another validator may take it.
    assert!(n.eligible(&change(2, first.digest().unwrap(), validator(4, add(2, 9)))));
    let second = change(2, first.digest().unwrap(), validator(0, Remove));
    ratify_solo(&mut n, &second);
    let prev = second.digest().unwrap();
    refuse(&mut n, change(3, prev, validator(1, Remove)));
    assert!(n.eligible(&change(3, prev, validator(0, add(0, 1)))));
    let third = change(3, prev, removal(0, 0));
    ratify_solo(&mut n, &third);
    assert_eq!(
        n.slot_state().coin_keys,
        BTreeSet::from([(six().ids[1], coin_key(1))])
    );
    for body in [removal(1, 1), removal(0, 0)] {
        assert!(!n.eligible(&change(4, third.digest().unwrap(), body)));
    }
    let fourth = change(4, third.digest().unwrap(), validator(0, add(1, 7)));
    ratify_solo(&mut n, &fourth);
    assert_eq!(
        n.slot_state().validators[&six().ids[0]],
        ValidatorKeys::new(six().public[1], bk(7))
    );
    assert!(restart(&mut n, 0, &mut Schedule(42)).is_empty());
}

#[test]
fn cob_13_unknown_lower_rule_preserves_validator_and_coin_support() {
    for body in [
        AmendmentBody::RuleSwitch {
            name: "new".into(),
            enabled: true,
        },
        AmendmentBody::Setting {
            name: "future".into(),
            value: 1,
        },
    ] {
        let mut n = node(0, uniform(0));
        let a = change(1, START, body);
        n.receive(&frame(1, 1, Init(a.clone()))).unwrap();
        assert!(!n.eligible(&a));
        proof(&mut n, 1, val(&a, STEP));
        assert!(!n.slot_state().rules_known);
        let prev = a.digest().unwrap();
        assert!(!n.eligible(&fee(2, prev, 1)));
        assert!(!n.eligible(&change(
            2,
            prev,
            AmendmentBody::RuleSwitch {
                name: "upgrade".into(),
                enabled: true
            }
        )));
        for body in [
            AmendmentBody::Validator {
                id: six().ids[0],
                action: ValidatorAction::Remove,
            },
            AmendmentBody::RemoveCoinKey {
                dealer: six().ids[0],
                key: coin_key(0),
            },
        ] {
            let next = change(2, prev, body);
            n.receive(&frame(1, 2, Init(next.clone()))).unwrap();
            assert_eq!(codes(&n.operator_yes(next.clone()).unwrap()), [2]);
            assert!(n.supports(&next));
        }
    }
}

#[test]
fn slots_democracy_late_weak_echo_yes_and_no_replay_even_for_other_proposers() {
    let mut n = node(0, uniform(0));
    let losing = fee(1, START, 1);
    let winner = fee(1, START, 2);
    let d = losing.digest().unwrap();
    let proposer = six().ids[5];
    for i in 1..=2 {
        let out = n
            .receive(&frame(
                i,
                1,
                Echo {
                    proposer,
                    amendment_digest: d,
                },
            ))
            .unwrap();
        assert_eq!(codes(&out), if i == 1 { vec![] } else { vec![22] });
    }
    assert_eq!(codes(&n.operator_yes(losing.clone()).unwrap()), [2]);
    assert!(n.supports(&losing));
    assert_eq!(codes(&n.propose(winner.clone()).unwrap()), [1]);
    assert!(!n.supports(&winner));
    assert_eq!(codes(&n.operator_yes(winner.clone()).unwrap()), [2]);
    proof(&mut n, 1, val(&winner, STEP));
    assert!(!n.supports(&losing));
    assert!(n.operator_yes(losing.clone()).unwrap().is_empty());
    assert_eq!(
        n.stored_state().operator_yeses,
        std::slice::from_ref(&winner)
    );
    let later = fee(2, winner.digest().unwrap(), 1);
    for _ in 0..2 {
        assert!(n
            .receive(&frame(3, 1, Init(losing.clone())))
            .unwrap()
            .is_empty());
        assert!(n
            .receive(&frame(4, 2, Init(later.clone())))
            .unwrap()
            .is_empty());
        assert!(!n.supports(&later));
        restart(&mut n, 0, &mut Schedule(13));
    }
    assert_eq!(codes(&n.operator_yes(later).unwrap()), [2]);
}

// Use the same injectable coin-key validator as these nodes. The STEP 1
// helper only admits its own single generator fixture.
fn codes(out: &[Outbound]) -> Vec<u8> {
    out.iter()
        .map(|o| parse(&o.frame).unwrap().body.type_code())
        .collect()
}

#[test]
fn cob_14_skipped_checks_recover_in_order_with_backwards_clock_and_final_z() {
    let mut n = node(0, uniform(0));
    assert!(n.tick(STEP - 1).unwrap().is_empty());
    let times = |out: Vec<Outbound>| {
        out.iter()
            .map(|o| match read(0, &o.frame).body {
                Check { time, pairs } if pairs.is_empty() => time,
                _ => panic!("unexpected send"),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(times(n.tick(2 * STEP + 1).unwrap()), [STEP, 2 * STEP]);
    assert!(n.tick(2 * STEP - 1).unwrap().is_empty());
    assert!(restart(&mut n, 0, &mut Schedule(6)).is_empty());
    assert!(n.tick(2 * STEP).unwrap().is_empty());
    assert_eq!(
        times(n.tick(6 * STEP + 2).unwrap()),
        [3 * STEP, 4 * STEP, 5 * STEP, 6 * STEP]
    );
    assert!(restart(&mut n, 0, &mut Schedule(14)).is_empty());
    assert!(n.tick(STEP).unwrap().is_empty());
    assert!(n.tick(7 * STEP - 1).unwrap().is_empty());
    assert_eq!(times(n.tick(7 * STEP).unwrap()), [7 * STEP]);
    // Pause past a final block Z skips already-covered CHECK times even after
    // an earlier CHECK is on disk (COB-14 / COB-19 (3)).
    n.mark_block_final(10 * STEP, []).unwrap();
    assert!(n.tick(10 * STEP).unwrap().is_empty());
    assert_eq!(times(n.tick(11 * STEP).unwrap()), [11 * STEP]);

    let mut n = node(0, uniform(0));
    n.mark_block_final(4 * STEP, []).unwrap();
    assert!(n.is_complete_up_to(4 * STEP));
    assert!(!n.is_complete_up_to(4 * STEP + 1));
    assert!(!n.is_complete_up_to(5 * STEP));
    assert!(n.tick(4 * STEP).unwrap().is_empty());
    assert_eq!(times(n.tick(6 * STEP).unwrap()), [5 * STEP, 6 * STEP]);
    let v = val(&fee(1, START, 2), STEP);
    n.mark_block_final(7 * STEP, [(1, v)]).unwrap();
    assert!(!n.is_complete_up_to(STEP));
    proof(&mut n, 1, v);
    assert!(n.is_complete_up_to(7 * STEP));
    assert_eq!(n.mark_block_final(6 * STEP, []), Err(Error::InvalidTime));
    assert_eq!(
        n.mark_block_final(7 * STEP + 4, []),
        Err(Error::InvalidTime)
    );
    assert_eq!(
        n.mark_block_final(8 * STEP, [(0, v)]),
        Err(Error::WrongSlot)
    );
    let max_t = u64::MAX - (u64::MAX % STEP);
    let mut end = solo();
    end.mark_block_final(max_t - STEP, []).unwrap();
    assert_eq!(times(end.tick(u64::MAX).unwrap()), [max_t]);
    assert!(end.tick(u64::MAX).unwrap().is_empty());
    assert!(end.is_complete_up_to(max_t));
    assert_eq!(end.first_incomplete_time(), None);
}

#[test]
fn cob_14_named_and_weak_accept_stay_active_until_final_listing() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let b = fee(1, START, 2);
    n.propose(a.clone()).unwrap();
    n.propose(b.clone()).unwrap();
    // No local CHECK, clock input or operator approval is necessary.
    let d = a.digest().unwrap();
    for i in 1..=5 {
        let out = n.receive(&frame(i, 0, check(STEP, &[(1, d)]))).unwrap();
        assert_eq!(codes(&out), if i == 5 { vec![5] } else { vec![] });
    }
    assert!(!n.is_complete_up_to(STEP));
    for i in 1..=4 {
        let out = n.receive(&frame(i, 1, accept(val(&a, STEP)))).unwrap();
        assert_eq!(codes(&out), if i == 4 { vec![7] } else { vec![] });
    }
    assert!(n.is_valid(1, val(&a, STEP)));
    for i in 1..=4 {
        n.receive(&frame(
            i,
            1,
            Ready {
                proposer: six().ids[1],
                amendment_digest: b.digest().unwrap(),
            },
        ))
        .unwrap();
    }
    assert!(n.pending().is_empty());
    proof(&mut n, 1, val(&a, STEP));
    assert!(n.is_complete_up_to(STEP));
    n.mark_block_final(STEP, []).unwrap();
    for i in 1..=4 {
        let bytes = frame(i, 1, accept(val(&b, 2 * STEP)));
        let out = n.receive(&bytes).unwrap();
        assert_eq!(codes(&out), if i == 2 { vec![5] } else { vec![] });
        assert!(n.receive(&bytes).unwrap().is_empty());
    }
    assert!(n.is_valid(1, val(&b, 2 * STEP)));
    assert_eq!(n.ratified()[&1], val(&a, STEP));
    n.mark_block_final(2 * STEP, [(1, val(&a, STEP))]).unwrap();
    for i in 1..=5 {
        assert!(n
            .receive(&frame(i, 0, check(3 * STEP, &[(1, d)])))
            .unwrap()
            .is_empty());
        assert!(n
            .receive(&frame(i, 1, accept(val(&a, 3 * STEP))))
            .unwrap()
            .is_empty());
    }
    assert!(!n.is_valid(1, val(&a, 3 * STEP)));
    assert!(restart(&mut n, 0, &mut Schedule(6)).is_empty());

    // Even a final listing cannot suppress proof catch-up.
    let mut slow = node(0, uniform(0));
    slow.mark_block_final(2 * STEP, [(1, val(&a, STEP))])
        .unwrap();
    let sends = proof(&mut slow, 1, val(&a, STEP));
    assert_eq!(codes(&sends).iter().filter(|&&kind| kind == 5).count(), 1);
    assert!(slow.is_complete_up_to(2 * STEP));
}

#[test]
fn cob_14_cob_16_final_coverage_requires_the_exact_ratified_value() {
    let a = fee(1, START, 1);
    let b = fee(1, START, 2);
    let chosen = val(&a, STEP);
    for listed in [val(&b, 2 * STEP), val(&b, STEP), val(&a, 2 * STEP), chosen] {
        let mut n = node(0, uniform(0));
        n.mark_block_final(2 * STEP, [(1, listed)]).unwrap();
        assert!(!n.is_complete_up_to(2 * STEP));
        proof(&mut n, 1, chosen);
        assert_eq!(n.ratified()[&1], chosen);
        assert_eq!(n.is_complete_up_to(2 * STEP), listed == chosen);
        restart(&mut n, 0, &mut Schedule(930));
        assert_eq!(n.is_complete_up_to(2 * STEP), listed == chosen);
        assert_eq!(
            n.first_incomplete_time(),
            Some(if listed == chosen { 3 * STEP } else { STEP })
        );
        // Probe COB-14 activity with weak support for another time.
        let late = accept(val(&a, 3 * STEP));
        n.receive(&frame(1, 1, late.clone())).unwrap();
        let out = n.receive(&frame(2, 1, late)).unwrap();
        assert_eq!(codes(&out).contains(&5), listed != chosen);
    }
}

#[test]
fn cob_16_final_list_validation_is_atomic_and_checks_stored_metadata() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    let other = val(&a, 2 * STEP);
    let empty = n.stored_state();
    for time in [0, STEP + 1, 3 * STEP] {
        assert_eq!(
            n.mark_block_final(2 * STEP, [(1, val(&a, time))]),
            Err(Error::InvalidTime)
        );
    }
    assert_eq!(
        n.mark_block_final(2 * STEP, [(1, v), (1, other)]),
        Err(Error::InconsistentLog)
    );
    assert_eq!(n.stored_state(), empty);
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    let mut stored = n.stored_state();
    assert_eq!(
        n.mark_block_final(
            2 * STEP,
            [
                (2, val(&fee(2, v.amendment_digest, 2), 2 * STEP)),
                (1, other)
            ]
        ),
        Err(Error::InconsistentLog)
    );
    assert_eq!(n.stored_state(), stored);
    stored.listed_amendments.insert(1, other);
    assert!(matches!(restore(0, &stored), Err(Error::InvalidTime)));
    stored.final_block_z = None;
    assert!(matches!(restore(0, &stored), Err(Error::InconsistentLog)));
}

#[test]
fn cob_4_used_open_view_survives_losing_the_preceding_proof() {
    let mut n = node(0, uniform(0));
    proof(&mut n, 1, val(&fee(1, START, 1), STEP));
    assert_eq!(n.lowest_unratified_slot(), 2);
    for i in 1..=5 {
        n.receive(&frame(i, 0, check(STEP, &[]))).unwrap();
    }
    assert!(n.is_complete_up_to(STEP));
    let mut stored = n.stored_state();
    assert_eq!(stored.used_through, 2);
    stored
        .stored_frames
        .retain(|raw| parse(raw).unwrap().sender == six().ids[0]);
    let (mut n, _) = restore(0, &stored).unwrap();
    assert_eq!(n.lowest_unratified_slot(), 1);
    let ids = &six().ids;
    let next = TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[..5], 1, 4)]).unwrap();
    assert_eq!(n.install_view(next), Err(Error::InvalidView));
}

#[test]
fn cob_4_check_from_dropped_member_stops_only_after_old_slots_finish() {
    let ids = &six().ids;
    let mut n = node(0, uniform(0));
    let next = TrustView::new(chain(), ids[0], 5, 3, vec![subset(&ids[..5], 1, 4)]).unwrap();
    assert!(n.install_view(next).unwrap().is_empty());
    let first = val(&fee(1, START, 1), STEP);
    let second = val(&fee(2, first.amendment_digest, 2), 2 * STEP);
    proof(&mut n, 1, first);
    proof(&mut n, 2, second);
    assert_eq!(n.lowest_unratified_slot(), 3);
    n.mark_block_final(STEP, [(1, first)]).unwrap();
    // Four peers in View 1 name (2, d2) at 3 * STEP; the dropped fifth member
    // completes strong support under View 1 and must trigger our ACCEPT for slot 2.
    let d2 = second.amendment_digest;
    for i in 1..=4 {
        let out = n
            .receive(&frame(i, 0, check(3 * STEP, &[(2, d2)])))
            .unwrap();
        assert!(!codes(&out).contains(&5));
    }
    let old = frame(5, 0, check(3 * STEP, &[(2, d2)]));
    let out = n.receive(&old).unwrap();
    assert!(codes(&out).contains(&5));
    assert!(n.stored_messages().contains(&old));
    n.mark_block_final(2 * STEP, [(2, second)]).unwrap();
    for _ in 0..2 {
        let before = n.stored_state();
        let late = frame(5, 0, check(4 * STEP, &[(3, START)]));
        assert!(n.receive(&late).unwrap().is_empty());
        assert_eq!(before, n.stored_state());
        restart(&mut n, 0, &mut Schedule(44));
        assert!(n.stored_messages().contains(&old));
    }
}

#[test]
fn cob_4_three_view_non_contiguous_active_slot_ignores_finished_middle_view() {
    let ids = &six().ids;
    let v1 = TrustView::new(chain(), ids[0], 1, 1, vec![subset(&ids[..5], 1, 4)]).unwrap();
    let v2_members = vec![ids[0], ids[1], ids[2], ids[3], ids[5]];
    let v2 = TrustView::new(chain(), ids[0], 2, 2, vec![subset(&v2_members, 1, 4)]).unwrap();
    let v3 = TrustView::new(chain(), ids[0], 3, 3, vec![subset(&ids[..5], 1, 4)]).unwrap();
    let mut n = node(0, v1);
    assert!(n.install_view(v2).unwrap().is_empty());
    assert!(n.install_view(v3).unwrap().is_empty());

    let a1 = fee(1, START, 1);
    let v_slot1 = val(&a1, STEP);
    let a2 = fee(2, v_slot1.amendment_digest, 2);
    let v_slot2 = val(&a2, 2 * STEP);
    // Ratify slot 1 under View 1 (members 0..=4) and slot 2 under View 2 (members 0,1,2,3,5).
    for i in 1..=3 {
        for body in [
            accept(v_slot1),
            ValueFinish {
                round: 0,
                value: v_slot1,
            },
            finish(true),
        ] {
            n.receive(&frame(i, 1, body)).unwrap();
        }
    }
    for i in [1, 2, 3, 5] {
        for body in [
            accept(v_slot2),
            ValueFinish {
                round: 0,
                value: v_slot2,
            },
            finish(true),
        ] {
            n.receive(&frame(i, 2, body)).unwrap();
        }
    }
    assert_eq!(n.lowest_unratified_slot(), 3);
    // Finalize ONLY slot 2, leaving slot 1 active (View 1) and slot 3 open (View 3).
    // View 2 has no active slots left, so member 5 (only in View 2) must be ignored.
    n.mark_block_final(2 * STEP, [(2, v_slot2)]).unwrap();
    let before = n.stored_state();
    let from_middle_only = frame(5, 0, check(3 * STEP, &[(3, START)]));
    assert!(n.receive(&from_middle_only).unwrap().is_empty());
    assert_eq!(before, n.stored_state());

    // Member 4 (trusted by active View 1 and open View 3) is still heard.
    let from_active = frame(4, 0, check(3 * STEP, &[(1, v_slot1.amendment_digest)]));
    assert!(!n.receive(&from_active).unwrap().is_empty());
    assert!(n.stored_messages().contains(&from_active));
}

#[test]
fn cob_4_changing_named_uses_slot_view_complete_uses_lowest_open_view() {
    let ids = &six().ids;
    let mut first = view(ids[0], vec![subset(&ids[1..2], 0, 1)]);
    first.first_slot = 3;
    let mut n = node(0, first.clone());
    assert_eq!(n.view_for_slot(1), &first);
    let mut next = TrustView::new(chain(), ids[0], 5, 4, vec![subset(&ids[2..3], 0, 1)]).unwrap();
    for (number, k, owner) in [(4, 4, 0), (6, 0, 0), (6, 1, 0), (6, 3, 0), (6, 4, 1)] {
        let mut bad = next.clone();
        bad.number = number;
        bad.first_slot = k;
        bad.owner = ids[owner];
        assert_eq!(n.install_view(bad), Err(Error::InvalidView));
    }
    let mut bad = next.clone();
    bad.chain.protocol_version += 1;
    assert_eq!(n.install_view(bad), Err(Error::InvalidView));
    n.install_view(next.clone()).unwrap();
    let d = fee(4, START, 1).digest().unwrap();
    let out = n.receive(&frame(2, 0, check(STEP, &[(4, d)]))).unwrap();
    assert_eq!(codes(&out), [5, 22]);
    assert_eq!(read(0, &out[0].frame).slot, 4);
    assert!(!n.is_complete_up_to(STEP));
    n.receive(&frame(1, 0, check(STEP, &[]))).unwrap();
    assert!(n.is_complete_up_to(STEP));
    for k in 1..=3 {
        let a = fee(k, n.slot_state().previous, k);
        n.receive(&frame(1, k, Init(a.clone()))).unwrap();
        let x = val(&a, STEP * k);
        for body in [accept(x), finish(true), ValueFinish { round: 0, value: x }] {
            n.receive(&frame(1, k, body)).unwrap();
        }
    }
    assert_eq!(n.lowest_unratified_slot(), 4);
    assert_eq!(n.view_for_slot(4), &next);
    assert!(!n.is_complete_up_to(STEP));
    next.first_slot = 5;
    next.number = 6;
    n.install_view(next).unwrap();
    let mut used = node(0, uniform(0));
    proof(&mut used, 1, val(&fee(1, START, 1), STEP));
    let future = |k| TrustView::new(chain(), ids[0], 9, k, vec![subset(&ids[..4], 1, 3)]).unwrap();
    assert_eq!(used.install_view(future(2)), Err(Error::InvalidView));
    used.propose(fee(6, START, 6)).unwrap();
    assert_eq!(used.install_view(future(3)), Err(Error::InvalidView));
    used.install_view(future(7)).unwrap();
    // A single liar's CHECK naming an arbitrary far-future slot must never
    // block installing a new view under COB-4 (3).
    used.receive(&frame(LIAR, 0, check(2 * STEP, &[(999_999, d)])))
        .unwrap();
    used.install_view(TrustView::new(chain(), ids[0], 10, 8, vec![subset(ids, 1, 5)]).unwrap())
        .unwrap();
}

#[test]
fn cob_4_rebind_unanswered_future_mail_and_freeze_on_every_local_send() {
    let ids = &six().ids;
    let a = fee(3, START, 1);
    let d = a.digest().unwrap();
    let next = TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[1..2], 0, 1)]).unwrap();
    let mut n = node(0, uniform(0));
    n.receive(&frame(1, 3, Init(a.clone()))).unwrap();
    n.receive(&frame(
        1,
        3,
        Ready {
            proposer: ids[1],
            amendment_digest: d,
        },
    ))
    .unwrap();
    assert!(n.pending().is_empty());
    assert_eq!(codes(&n.install_view(next.clone()).unwrap()), [3]);
    assert!(n.pending().contains(&(3, d)));
    assert!(restart(&mut n, 0, &mut Schedule(4)).is_empty());
    for body in [
        accept(val(&a, STEP)),
        finish(false),
        ValueInit {
            round: 1,
            value: val(&a, STEP),
        },
        Ready {
            proposer: ids[2],
            amendment_digest: d,
        },
    ] {
        let mut n = node(0, uniform(0));
        for i in 1..=2 {
            n.receive(&frame(i, 3, body.clone())).unwrap();
        }
        assert_eq!(n.install_view(next.clone()), Err(Error::InvalidView));
        restart(&mut n, 0, &mut Schedule(4));
        assert_eq!(n.install_view(next.clone()), Err(Error::InvalidView));
    }
}

#[test]
fn cob_4_cob_16_nonuniform_subsets_ignore_unratified_lies_and_answer_asymmetric_gets() {
    let ids = &six().ids;
    let asymmetric = view(
        ids[0],
        vec![subset(&ids[..4], 1, 3), subset(&ids[1..5], 1, 3)],
    );
    let mut n = node(0, asymmetric);
    let a = fee(1, START, 1);
    n.propose(a.clone()).unwrap();
    let d = a.digest().unwrap();
    let before = n.stored_state();
    let req = frame(5, 0, GetAmendment(d));
    let answer = n.receive(&req).unwrap();
    assert_eq!(answer[0].recipient, Some(ids[5]));
    assert_eq!(read(0, &answer[0].frame).body, Amendment(a.clone()));
    let mut bad = req;
    *bad.last_mut().unwrap() ^= 1;
    assert!(matches!(n.receive(&bad), Err(Error::Signature(_))));
    assert!(n
        .receive(&frame(5, 0, check(STEP, &[])))
        .unwrap()
        .is_empty());
    assert_eq!(before, n.stored_state());
    n.tick(STEP).unwrap();
    for i in [1, 2] {
        n.receive(&frame(i, 0, check(STEP, &[]))).unwrap();
    }
    assert!(!n.is_complete_up_to(STEP));
    n.receive(&frame(3, 0, check(STEP, &[(999, d)]))).unwrap();
    assert!(!n.is_complete_up_to(STEP));
    n.receive(&frame(4, 0, check(STEP, &[]))).unwrap();
    assert!(n.is_complete_up_to(STEP));
    for i in 0..=4 {
        let out = if i == 0 {
            n.tick(2 * STEP).unwrap()
        } else {
            n.receive(&frame(i, 0, check(2 * STEP, &[(1, d)]))).unwrap()
        };
        assert_eq!(codes(&out).contains(&5), i == 3);
    }
}

fn ready_quorum(n: &mut SlotsEngine<'_>, a: &Amendment) {
    let proposer = six().ids[1];
    let amendment_digest = a.digest().unwrap();
    for i in 1..=4 {
        n.receive(&frame(
            i,
            a.slot,
            Ready {
                proposer,
                amendment_digest,
            },
        ))
        .unwrap();
    }
    assert!(n.accepted(Ballot {
        proposer,
        slot: a.slot,
        amendment_digest
    }));
}

fn assert_check(n: &mut SlotsEngine<'_>, time: u64, pairs: &[(u64, Digest)]) {
    let sends = n.tick(time).unwrap();
    assert_eq!(sends.len(), 1);
    assert_eq!(read(0, &sends[0].frame).body, check(time, pairs));
}

#[test]
fn cob_5_pending_survives_missing_peer_readies_before_and_after_first_check() {
    let a = fee(1, START, 2);
    let pair = (1, a.digest().unwrap());
    for checked in [false, true] {
        let mut n = node(0, uniform(0));
        ready_quorum(&mut n, &a);
        if checked {
            assert_check(&mut n, STEP, &[pair]);
        }
        let mut stored = n.stored_state();
        assert_eq!(stored.pending, BTreeSet::from([pair]));
        stored
            .stored_frames
            .retain(|raw| parse(raw).unwrap().sender == six().ids[0]);
        let (mut recovered, _) = restore(0, &stored).unwrap();
        assert_eq!(recovered.pending(), &stored.pending);
        assert_check(
            &mut recovered,
            if checked { 2 * STEP } else { STEP },
            &[pair],
        );
    }
}

#[test]
fn cob_5_validity_survives_missing_peer_accepts_with_or_without_round_zero_elect() {
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    for later_proof in [false, true] {
        let mut n = node(0, uniform(0));
        if later_proof {
            // The last ACCEPT completes a round-one proof immediately.
            // No round-zero ELECT or CONT ever witnesses local validity.
            for body in [
                finish(false),
                BinaryMessage::Finish { bit: true }.into_body(1),
                ValueFinish { round: 1, value: v },
            ] {
                for i in 1..=4 {
                    n.receive(&frame(i, 1, body.clone())).unwrap();
                }
            }
        }
        for i in 1..=4 {
            n.receive(&frame(i, 1, accept(v))).unwrap();
        }
        assert!(n.is_valid(1, v));
        assert_eq!(n.ratified().contains_key(&1), later_proof);
        let mut stored = n.stored_state();
        assert_eq!(stored.slots_with_valid_value, BTreeSet::from([1]));
        assert_eq!(
            stored.stored_frames.iter().any(|raw| matches!(
                parse(raw).unwrap().body,
                ValueElect { round: 0, .. } | ValueCont { round: 0, .. }
            )),
            !later_proof
        );
        stored.stored_frames.retain(|raw| {
            let msg = parse(raw).unwrap();
            msg.sender == six().ids[0] || !matches!(msg.body, Accept { .. })
        });
        if !later_proof {
            // ELECT alone must also restore the exact value and bar a conflicting P.
            stored.slots_with_valid_value.clear();
        }
        let (mut recovered, _) = restore(0, &stored).unwrap();
        assert!(recovered.ratified().is_empty());
        assert_eq!(recovered.is_valid(1, v), !later_proof);
        assert!(recovered.stored_state().slots_with_valid_value.contains(&1));
        ready_quorum(&mut recovered, &a);
        assert!(recovered.pending().is_empty());
        assert_check(&mut recovered, STEP, &[]);

        stored.pending.insert((1, v.amendment_digest));
        assert!(matches!(restore(0, &stored), Err(Error::InconsistentLog)));
    }
}

#[test]
fn cob_5_round_zero_cont_restores_all_valid_values_without_peer_accepts() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let values = [val(&a, STEP), val(&a, 2 * STEP)];
    for v in values {
        for i in 1..=4 {
            n.receive(&frame(i, 1, accept(v))).unwrap();
        }
    }
    for i in 1..=4 {
        n.receive(&frame(
            i,
            1,
            ValueElect {
                round: 0,
                value: values[0],
            },
        ))
        .unwrap();
    }
    let mut stored = n.stored_state();
    stored
        .stored_frames
        .retain(|raw| parse(raw).unwrap().sender == six().ids[0]);
    assert!(stored
        .stored_frames
        .iter()
        .any(|raw| matches!(parse(raw).unwrap().body, ValueCont { round: 0, .. })));
    let (recovered, _) = restore(0, &stored).unwrap();
    for v in values {
        assert!(recovered.is_valid(1, v));
    }
}

#[test]
fn cob_5_recovery_rejects_zero_slots_in_local_state() {
    let empty = node(0, uniform(0)).stored_state();
    let mut stored = empty.clone();
    stored.pending.insert((0, START));
    assert!(matches!(restore(0, &stored), Err(Error::InconsistentLog)));
    let mut stored = empty.clone();
    stored.slots_with_valid_value.insert(0);
    assert!(matches!(restore(0, &stored), Err(Error::InconsistentLog)));
    let mut stored = empty;
    stored.stored_coins.insert(0, ValueCoins::default());
    assert!(matches!(restore(0, &stored), Err(Error::WrongSlot)));
}

#[test]
fn cob_5_fetched_amendment_survives_loss_of_the_requesting_echo() {
    let mut n = node(0, uniform(0));
    let b = fee(1, START, 2);
    let d = b.digest().unwrap();
    let fetched = frame(1, 0, Amendment(b.clone()));
    assert_eq!(n.receive(&fetched), Err(Error::WrongAmendment));
    let echo = frame(
        1,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: d,
        },
    );
    let second = frame(2, 1, parse(&echo).unwrap().body);
    assert!(n.receive(&echo).unwrap().is_empty());
    assert_eq!(codes(&n.receive(&second).unwrap()), [22]);
    n.receive(&fetched).unwrap();
    let mut stored = n.stored_state();
    stored
        .stored_frames
        .retain(|raw| raw != &echo && raw != &second);
    let (recovered, sends) = restore(0, &stored).unwrap();
    assert!(sends.is_empty());
    assert_eq!(recovered.amendment(d), Some(&b));
    assert_eq!(recovered.stored_messages(), [fetched]);
    *stored.stored_frames[0].last_mut().unwrap() ^= 1;
    assert!(matches!(restore(0, &stored), Err(Error::Signature(_))));
}

#[test]
fn cob_5_cob_15_out_of_order_proofs_recover_then_apply_fetched_texts_in_order() {
    let mut n = node(0, uniform(0));
    let a = change(
        1,
        START,
        AmendmentBody::RuleSwitch {
            name: "upgrade".into(),
            enabled: true,
        },
    );
    let b = fee(2, a.digest().unwrap(), 200);
    let c = fee(3, b.digest().unwrap(), 150);
    n.operator_yes(c.clone()).unwrap();
    assert!(n.receive(&frame(1, 3, Init(c.clone()))).unwrap().is_empty());
    assert!(!n.supports(&c));
    proof(&mut n, 2, val(&b, 2 * STEP));
    assert!(n.ratified().is_empty());
    assert_eq!(
        n.value_run(2).unwrap().result(),
        Some((val(&b, 2 * STEP), 0))
    );
    let requests = restart(&mut n, 0, &mut Schedule(7));
    assert_eq!(requests.len(), 4);
    assert!(requests
        .iter()
        .all(|o| read(0, &o.frame).body == GetAmendment(b.digest().unwrap())));
    proof(&mut n, 1, val(&a, STEP));
    assert_eq!(
        n.ratified(),
        &BTreeMap::from([(1, val(&a, STEP)), (2, val(&b, 2 * STEP))])
    );
    assert_eq!(n.lowest_unratified_slot(), 3);
    assert_eq!(n.slot_state().applied_through, 0);
    assert!(!n.supports(&c));
    assert_eq!(
        n.receive(&frame(1, 0, Amendment(fee(2, START, 200)))),
        Err(Error::WrongAmendment)
    );
    let fetched = frame(2, 0, Amendment(b.clone()));
    n.receive(&fetched).unwrap();
    assert_eq!(n.slot_state().applied_through, 0);
    let requests = restart(&mut n, 0, &mut Schedule(90));
    assert_eq!(requests.len(), 4);
    assert!(requests
        .iter()
        .all(|o| read(0, &o.frame).body == GetAmendment(a.digest().unwrap())));
    assert!(n.stored_messages().contains(&fetched));
    assert_eq!(n.amendment(b.digest().unwrap()), Some(&b));
    let out = n.receive(&frame(1, 0, Amendment(a))).unwrap();
    assert_eq!(codes(&out), [2]);
    assert!(n.supports(&c));
    assert_eq!(n.slot_state().applied_through, 2);
    assert_eq!(n.slot_state().settings["fee"], 200);
    assert!(restart(&mut n, 0, &mut Schedule(97)).is_empty());
    assert!(n.supports(&c));
}

#[test]
fn cob_5_cob_20_authenticate_duplicates_caps_and_recover_with_expanded_keys() {
    let mut n = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public[..2],
        genesis(),
        &|_| true,
    )
    .unwrap();
    let a = fee(1, START, 5);
    let d = a.digest().unwrap();
    let first = check(STEP, &[(1, d)]);
    let conflict = check(STEP, &[]);
    let vote = accept(val(&a, STEP));
    let bytes = frame(1, 0, first.clone());
    let another = frame(1, 0, first);
    let mut bad = another.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(
        n.receive(&frame(2, 0, conflict.clone())),
        Err(Error::WrongSigner)
    );
    assert!(n.receive(&bytes).unwrap().is_empty());
    assert!(n.receive(&another).unwrap().is_empty());
    assert!(n
        .receive(&frame(1, 0, conflict.clone()))
        .unwrap()
        .is_empty());
    assert!(matches!(n.receive(&bad), Err(Error::Signature(_))));
    let accept1 = frame(1, 1, vote.clone());
    assert!(n.receive(&accept1).unwrap().is_empty());
    assert!(n.receive(&frame(1, 1, vote.clone())).unwrap().is_empty());
    assert_eq!(n.stored_messages(), [bytes.clone(), accept1.clone()]);
    let mut stored = n.stored_state();
    stored
        .stored_frames
        .extend([another, frame(1, 1, vote.clone())]);
    let (mut recovered, due) = restore(0, &stored).unwrap();
    assert_eq!(recovered.stored_messages(), [bytes, accept1]);
    assert!(due.is_empty());
    assert_eq!(
        codes(&recovered.receive(&frame(2, 1, vote)).unwrap()),
        [5, 22]
    );
    for offending in [
        frame(1, 0, conflict),
        frame(1, 0, GetAmendment(d)),
        frame(0, 0, Amendment(a.clone())),
    ] {
        stored.stored_frames.push(offending);
        assert!(matches!(restore(0, &stored), Err(Error::InconsistentLog)));
        stored.stored_frames.pop();
    }
    stored.stored_frames.push(bad);
    assert!(matches!(restore(0, &stored), Err(Error::Signature(_))));
    let mut g = genesis();
    g.first_time = 2 * STEP;
    let mut late =
        SlotsEngine::new(uniform(0), &six().keys[0], &six().public, g, &|_| true).unwrap();
    assert!(late.is_complete_up_to(STEP));
    for (k, body) in [(0, check(STEP, &[])), (1, accept(val(&a, STEP)))] {
        assert_eq!(late.receive(&frame(1, k, body)), Err(Error::InvalidTime));
    }
    assert!(late.stored_messages().is_empty());
}

#[test]
fn cob_5_atomic_failure_preserves_tick_vote_and_coin() {
    let mut wrong = signature::keygen_from_seed(MlDsa87, &[42; 32]).unwrap();
    wrong.public_key.clone_from(&six().keys[0].public_key);
    // Construction now signs the owner's view. Simulate a later signer
    // failure by loading a snapshot with an already signed view.
    assert!(matches!(
        SlotsEngine::new(uniform(0), &wrong, &six().public, genesis(), &|_| true),
        Err(Error::Signature(_))
    ));
    let before = node(0, uniform(0)).stored_state();
    let (mut n, _) =
        SlotsEngine::from_stored_state(genesis(), &wrong, &six().public, &before, &|_| true)
            .unwrap();
    let a = fee(1, START, 1);
    let before = n.stored_state();
    assert!(matches!(n.propose(a.clone()), Err(Error::Signature(_))));
    assert!(matches!(n.tick(2 * STEP), Err(Error::Signature(_))));
    assert_eq!(n.stored_state(), before);
    n.receive(&frame(1, 1, Init(a.clone()))).unwrap();
    let before = n.stored_state();
    assert!(matches!(
        n.operator_yes(a.clone()),
        Err(Error::Signature(_))
    ));
    assert_eq!(n.stored_state(), before);
    let v = val(&a, STEP);
    n.receive(&frame(1, 1, accept(v))).unwrap();
    let before = n.stored_state();
    assert!(matches!(
        n.receive(&frame(2, 1, accept(v))),
        Err(Error::Signature(_))
    ));
    assert_eq!(n.stored_state(), before);

    let mut n = solo();
    n.propose(a.clone()).unwrap();
    n.operator_yes(a).unwrap();
    n.tick(STEP).unwrap();
    let before = n.stored_state();
    let (mut broken, due) =
        SlotsEngine::from_stored_state(genesis(), &wrong, &six().public, &before, &|_| true)
            .unwrap();
    assert!(due.is_empty());
    assert!(matches!(
        broken.deliver_binary_coin(1, 0, 0, true),
        Err(Error::Signature(_))
    ));
    assert_eq!(broken.stored_state(), before);
    assert_eq!(broken.awaiting_binary_coins(1), [(0, 0)]);
    assert_eq!(
        n.deliver_binary_coin(2, 0, 0, true),
        Err(Error::UnexpectedCoin)
    );
    assert_eq!(
        n.deliver_value_coin(1, 0, [0; 48]),
        Err(Error::UnexpectedCoin)
    );
    n.deliver_binary_coin(1, 0, 0, true).unwrap();
    let mut bad = n.stored_state();
    bad.stored_coins.get_mut(&1).unwrap().binary[0].1.est = false;
    assert!(matches!(restore(0, &bad), Err(Error::InconsistentLog)));
}

#[test]
fn cob_5_unordered_catch_up_generates_only_newly_due_sends() {
    let a = fee(1, START, 5);
    let v = val(&a, STEP);
    let mut n = node(0, uniform(0));
    ready_quorum(&mut n, &a);
    n.propose(a).unwrap();
    let mut stored = n.stored_state();
    assert_eq!(stored.pending, BTreeSet::from([(1, v.amendment_digest)]));
    for i in 1..=4 {
        for body in [accept(v), finish(true), ValueFinish { round: 0, value: v }] {
            stored.stored_frames.push(frame(i, 1, body));
        }
    }
    shuffle(&mut stored.stored_frames, &mut Schedule(25));
    let (mut recovered, out) = restore(0, &stored).unwrap();
    for kind in [5, 8, 12] {
        assert_eq!(codes(&out).iter().filter(|&&k| k == kind).count(), 1);
    }
    assert_eq!(recovered.ratified()[&1], v);
    assert!(recovered.pending().is_empty());
    assert!(restart(&mut recovered, 0, &mut Schedule(13)).is_empty());
}

#[test]
fn cob_4_future_fetch_survives_view_change_without_counting_an_old_vote() {
    let ids = &six().ids;
    let mut n = node(0, uniform(0));
    let a = fee(3, START, 10);
    let d = a.digest().unwrap();
    let vote = Ready {
        proposer: ids[4],
        amendment_digest: d,
    };
    assert!(n
        .receive(&frame(
            5,
            3,
            Echo {
                proposer: ids[4],
                amendment_digest: d
            }
        ))
        .unwrap()
        .is_empty());
    assert_eq!(codes(&n.receive(&frame(4, 3, vote.clone())).unwrap()), [22]);
    let response = frame(4, 0, Amendment(a.clone()));
    n.receive(&response).unwrap();
    let v = TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[..4], 1, 3)]).unwrap();
    n.install_view(v).unwrap();
    assert_eq!(n.amendment(d), Some(&a));
    assert!(n.stored_messages().contains(&response));
    assert!(restart(&mut n, 0, &mut Schedule(17)).is_empty());
    assert_eq!(n.amendment(d), Some(&a));
    assert!(n.receive(&frame(1, 3, vote.clone())).unwrap().is_empty());
    assert_eq!(codes(&n.receive(&frame(2, 3, vote)).unwrap()), [3]);
}

#[test]
fn cob_13_withdrawal_prevents_new_echoes_and_preserves_signed_ones() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let d = a.digest().unwrap();
    n.operator_yes(a.clone()).unwrap();
    n.operator_withdraw_yes(d).unwrap();
    n.operator_withdraw_yes(d).unwrap();
    assert!(!n.supports(&a));
    assert!(n.receive(&frame(1, 1, Init(a.clone()))).unwrap().is_empty());

    // Create another run before withdrawing, so BOTH existing runs and
    // future proposers have to observe the change.
    n.receive(&frame(
        3,
        1,
        Echo {
            proposer: six().ids[2],
            amendment_digest: d,
        },
    ))
    .unwrap();
    let out = n.operator_yes(a.clone()).unwrap();
    assert_eq!(codes(&out), [2]);
    let signed = &out[0].frame;
    assert_eq!(
        read(0, signed).body,
        Echo {
            proposer: six().ids[1],
            amendment_digest: d
        }
    );
    n.operator_withdraw_yes(d).unwrap();
    assert!(n.stored_state().operator_yeses.is_empty());
    assert!(!n.supports(&a));
    for proposer in [2, 3] {
        assert!(n
            .receive(&frame(proposer, 1, Init(a.clone())))
            .unwrap()
            .is_empty());
    }
    restart(&mut n, 0, &mut Schedule(13));
    assert!(n.stored_messages().contains(signed));
    assert!(n.receive(&frame(4, 1, Init(a.clone()))).unwrap().is_empty());
    // The old vote still counts. Four peers plus our original ECHO enable READY.
    for i in 1..=4 {
        let out = n
            .receive(&frame(
                i,
                1,
                Echo {
                    proposer: six().ids[1],
                    amendment_digest: d,
                },
            ))
            .unwrap();
        assert_eq!(codes(&out).contains(&3), i == 4);
        assert!(!codes(&out).contains(&2));
    }
    proof(&mut n, 1, val(&a, STEP));
    assert_eq!(n.operator_withdraw_yes(d), Err(Error::WrongSlot));

    let mut approved = solo();
    ratify_solo(&mut approved, &a);
    assert_eq!(approved.operator_withdraw_yes(d), Err(Error::WrongSlot));
    assert!(approved.supports(&a));
}

#[test]
fn cob_13_yes_after_ready_acceptance_echoes_on_late_init() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    ready_quorum(&mut n, &a);
    let pending = n.pending().clone();
    assert!(n.operator_yes(a.clone()).unwrap().is_empty());
    assert!(n.supports(&a));
    assert_eq!(codes(&n.receive(&frame(1, 1, Init(a))).unwrap()), [2]);
    assert_eq!(n.pending(), &pending);
}

#[test]
fn cob_13_winning_approval_can_still_echo_for_a_late_proposer_after_restart() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    n.operator_yes(a.clone()).unwrap();
    proof(&mut n, 1, val(&a, STEP));
    assert_eq!(
        codes(&n.receive(&frame(2, 1, Init(a.clone()))).unwrap()),
        [2]
    );
    assert!(restart(&mut n, 0, &mut Schedule(22)).is_empty());
    assert_eq!(codes(&n.receive(&frame(3, 1, Init(a))).unwrap()), [2]);
}

#[test]
fn cob_4_buffered_peer_becomes_trusted_again_before_slot_use() {
    let mut n = node(0, uniform(0));
    let ids = &six().ids;
    let a = fee(4, START, 1);
    let d = a.digest().unwrap();
    n.receive(&frame(4, 4, Init(a))).unwrap();
    n.receive(&frame(
        4,
        4,
        Ready {
            proposer: ids[4],
            amendment_digest: d,
        },
    ))
    .unwrap();
    let drop_peer = TrustView::new(chain(), ids[0], 5, 2, vec![subset(&ids[..4], 1, 3)]).unwrap();
    assert!(n.install_view(drop_peer).unwrap().is_empty());
    assert!(n.pending().is_empty());
    let restore_peer =
        TrustView::new(chain(), ids[0], 6, 3, vec![subset(&ids[4..5], 0, 1)]).unwrap();
    assert_eq!(codes(&n.install_view(restore_peer).unwrap()), [3]);
    assert!(n.pending().contains(&(4, d)));
    assert!(restart(&mut n, 0, &mut Schedule(123)).is_empty());
}

#[test]
fn cob_5_slots_recover_with_missing_peer_mail_across_slots_and_replayed_peers() {
    let mut net = Network::new();
    let a1 = fee(1, START, 1);
    net.propose(1, &a1);
    net.drain();
    for i in 0..6 {
        net.tick(i, STEP);
    }
    net.settle(1, false, false);
    let d1 = a1.digest().unwrap();

    // Slot 2: two competing proposals so node 0 records both binary and value coins in slot 2.
    let a2 = fee(2, d1, 2);
    let b2 = fee(2, d1, 3);
    net.propose(1, &a2);
    net.propose(2, &b2);
    net.drain();
    for i in 0..6 {
        net.tick(i, 2 * STEP);
    }
    for _ in 0..8 {
        net.drain();
        for i in 0..6 {
            for (r, b) in net.nodes[i].awaiting_binary_coins(2) {
                let out = net.nodes[i].deliver_binary_coin(2, r, b, false).unwrap();
                net.send(i, out);
            }
            for r in net.nodes[i].awaiting_value_coins(2) {
                let out = net.nodes[i].deliver_value_coin(2, r, [7; 48]).unwrap();
                net.send(i, out);
            }
        }
        if net.nodes[0]
            .stored_state()
            .stored_coins
            .get(&2)
            .is_some_and(|c| !c.binary.is_empty() && !c.value.is_empty())
        {
            break;
        }
    }
    let full = net.nodes[0].stored_state();
    let saved_coins_slot2 = full.stored_coins.get(&2).cloned().expect("slot 2 coins");
    assert!(!saved_coins_slot2.binary.is_empty());
    assert!(!saved_coins_slot2.value.is_empty());

    // Keep ONLY node 0's own frames plus any fetched AMENDMENT referenced by own frames.
    // Drop EVERY peer vote across slots 1 and 2 (including slot 1 ratification proofs!).
    let me = six().ids[0];
    let mut dropped_peers = Vec::new();
    let mut own_only = full.clone();
    own_only.stored_frames.retain(|raw| {
        let msg = ParsedFrame::parse(raw, &|_| true).unwrap().message;
        let keep = msg.sender == me || matches!(msg.body, Amendment(_));
        if !keep {
            dropped_peers.push(raw.clone());
        }
        keep
    });
    assert!(!dropped_peers.is_empty());

    let (mut restored, due) =
        restore(0, &own_only).expect("missing peer mail must not refuse store");
    assert!(due.is_empty(), "own sends were already on disk");
    assert_eq!(restored.slot_state().applied_through, 0);
    assert_eq!(
        restored.stored_state().stored_coins.get(&2),
        Some(&saved_coins_slot2)
    );

    // Replay all dropped peer mail in reverse order and finish slot 2.
    dropped_peers.reverse();
    for raw in dropped_peers {
        let out = restored.receive(&raw).unwrap();
        net.send(0, out);
    }
    assert_eq!(restored.ratified().get(&1), Some(&val(&a1, STEP)));
    net.nodes[0] = restored;
    net.settle(2, true, false);
    assert_eq!(
        net.nodes[0].ratified().get(&1),
        net.nodes[1].ratified().get(&1)
    );
    assert_eq!(
        net.nodes[0].ratified().get(&2),
        net.nodes[1].ratified().get(&2)
    );
}

#[test]
fn cob_13_withdraw_yes_and_losing_yes_keep_text_and_fetch_missing_ratified_text() {
    let ids = &six().ids;
    let a = fee(1, START, 1);
    let da = a.digest().unwrap();
    let va = val(&a, STEP);

    // Concrete run (Init(A) missing):
    // 1. One peer alone cannot trigger a text fetch.
    let mut n = node(0, uniform(0));
    let out = n
        .receive(&frame(
            2,
            1,
            Echo {
                proposer: ids[1],
                amendment_digest: da,
            },
        ))
        .unwrap();
    assert!(out.is_empty());

    // 2. Operator calls operator_yes(A) with Init(A) still missing.
    assert!(n.operator_yes(a.clone()).unwrap().is_empty());

    // 3. Peers 1..=4 send Accept + ValueFinish; Peers 1..=3 send BinaryFinish(0, 1).
    for i in 1..=4 {
        n.receive(&frame(i, 1, accept(va))).unwrap();
        n.receive(&frame(
            i,
            1,
            ValueFinish {
                round: 0,
                value: va,
            },
        ))
        .unwrap();
    }
    for i in 1..=3 {
        n.receive(&frame(i, 1, finish(true))).unwrap();
    }
    assert_eq!(n.lowest_unratified_slot(), 1);

    // 4. Operator withdraws yes before Peer 4's BinaryFinish arrives.
    n.operator_withdraw_yes(da).unwrap();
    assert!(n.stored_state().operator_yeses.is_empty());

    // Save snapshot BEFORE Peer 2's Amendment(A) arrives so we can also test
    // restart after withdrawal with Init(A) and peer references missing.
    let withdrawn_snapshot = n.stored_state();

    // 5. Peer 2's authentic Amendment(A) reply arrives -> must NOT fail with WrongAmendment.
    assert!(n
        .receive(&frame(2, 0, Amendment(a.clone())))
        .unwrap()
        .is_empty());

    // 6. Peer 4's BinaryFinish(0, 1) ratifies slot 1 -> applied_through must advance to 1.
    n.receive(&frame(4, 1, finish(true))).unwrap();
    assert_eq!(n.lowest_unratified_slot(), 2);
    assert_eq!(n.slot_state().applied_through, 1);
    assert_eq!(n.slot_state().settings["fee"], 1);
    assert!(n.eligible(&fee(2, da, 2)));

    // Hard restart variant: withdraw yes, restart with Init(A) and Amendment(A)
    // absent (and operator_yeses empty), drop startup GetAmendment replies on the
    // wire, then deliver Peer 4's BinaryFinish(0, 1) which ratifies slot 1 without text.
    let (mut restarted, due) = restore(0, &withdrawn_snapshot).unwrap();
    assert!(restarted.amendment(da).is_none());
    assert!(due
        .iter()
        .any(|o| read(0, &o.frame).body == GetAmendment(da)));
    let out = restarted.receive(&frame(4, 1, finish(true))).unwrap();
    assert_eq!(restarted.lowest_unratified_slot(), 2);
    assert_eq!(restarted.slot_state().applied_through, 0);
    // BinaryFinish ratified slot 1 without text -> must ask Peer 4 for GetAmendment(dA).
    assert!(out
        .iter()
        .any(|o| o.recipient == Some(ids[4]) && read(0, &o.frame).body == GetAmendment(da)));
    // Subsequent tick must keep asking trusted peers while ratified text is still missing.
    let tick_out = restarted.tick(STEP).unwrap();
    assert!(tick_out
        .iter()
        .any(|o| read(0, &o.frame).body == GetAmendment(da)));
    // Delivering Amendment(A) must be accepted (never WrongAmendment) and unblock slot 2.
    restarted
        .receive(&frame(4, 0, Amendment(a.clone())))
        .unwrap();
    assert_eq!(restarted.slot_state().applied_through, 1);
    assert!(restarted.eligible(&fee(2, da, 2)));

    // Losing-yes variant: operator approves A (Init missing), B wins slot 1 and voids A
    // from yeses; late Amendment(A) must still be accepted both live and after restart.
    let b = fee(1, START, 2);
    let vb = val(&b, STEP);
    let mut loser = node(0, uniform(0));
    assert!(loser
        .receive(&frame(
            3,
            1,
            Echo {
                proposer: ids[3],
                amendment_digest: da
            }
        ))
        .unwrap()
        .is_empty());
    assert_eq!(
        codes(
            &loser
                .receive(&frame(
                    2,
                    1,
                    Echo {
                        proposer: ids[1],
                        amendment_digest: da,
                    },
                ))
                .unwrap()
        ),
        [22]
    );
    assert!(loser.operator_yes(a.clone()).unwrap().is_empty());
    proof(&mut loser, 1, vb);
    assert!(loser.stored_state().operator_yeses.is_empty());
    assert!(loser
        .receive(&frame(2, 0, Amendment(a.clone())))
        .unwrap()
        .is_empty());
    let loser_snap = loser.stored_state();
    let (mut loser_restarted, _) = restore(0, &loser_snap).unwrap();
    assert!(loser_restarted
        .receive(&frame(2, 0, Amendment(a)))
        .unwrap()
        .is_empty());
}

#[test]
fn cob_5_recovery_rejects_self_contradictory_local_state() {
    let ids = &six().ids;
    let a = fee(1, START, 1);
    let da = a.digest().unwrap();

    // Base honest state: own READY for (1, dA) + own CHECK({(1, dA)}, STEP).
    let mut n = node(0, uniform(0));
    ready_quorum(&mut n, &a);
    assert_check(&mut n, STEP, &[(1, da)]);
    let mut own_only = n.stored_state();
    own_only
        .stored_frames
        .retain(|raw| parse(raw).unwrap().sender == ids[0]);

    // 1. Dropping P without a valid value or ratification contradicts own CHECK({(1, dA)}, STEP).
    let mut dropped_pending = own_only.clone();
    dropped_pending.pending.clear();
    assert!(matches!(
        restore(0, &dropped_pending),
        Err(Error::InconsistentLog)
    ));

    // 2. Own CHECK({(1, dA)}, STEP) followed by own CHECK({}, 2*STEP) without valid value.
    let mut vanished_between_checks = own_only.clone();
    vanished_between_checks
        .stored_frames
        .push(frame(0, 0, check(2 * STEP, &[])));
    assert!(matches!(
        restore(0, &vanished_between_checks),
        Err(Error::InconsistentLog)
    ));

    // 3. Reappearing slot in own CHECKs even when slots_with_valid_value is set.
    let mut reappearing = own_only.clone();
    reappearing
        .stored_frames
        .push(frame(0, 1, accept(val(&a, STEP))));
    reappearing
        .stored_frames
        .push(frame(0, 0, check(2 * STEP, &[])));
    reappearing
        .stored_frames
        .push(frame(0, 0, check(3 * STEP, &[(1, da)])));
    reappearing.pending.clear();
    reappearing.slots_with_valid_value.insert(1);
    assert!(matches!(
        restore(0, &reappearing),
        Err(Error::InconsistentLog)
    ));
}

#[test]
fn cob_19_pruned_proof_without_own_accept_recovers_cleanly() {
    let ids = &six().ids;
    // Observer Validator 4 whose trust view excludes itself.
    let observer_view = TrustView::new(
        chain(),
        ids[4],
        1,
        1,
        vec![
            subset(&[ids[0], ids[1], ids[2], ids[3]], 1, 3),
            subset(&[ids[0], ids[1], ids[2], ids[5]], 1, 3),
        ],
    )
    .unwrap();
    let mut n = node(4, observer_view);
    let a = fee(1, START, 1);
    let va = val(&a, STEP);
    n.receive(&frame(0, 1, Init(a.clone()))).unwrap();
    for i in [0, 1, 2, 3, 5] {
        for body in [
            accept(va),
            finish(true),
            ValueFinish {
                round: 0,
                value: va,
            },
        ] {
            n.receive(&frame(i, 1, body)).unwrap();
        }
    }
    assert_eq!(n.ratified().get(&1), Some(&va));
    assert_eq!(n.slot_state().applied_through, 1);
    n.mark_block_final(STEP, [(1, va)]).unwrap();

    // Prune stored_frames under COB-19 (2) & (4) to ONLY the peers' proof frames + Init(A),
    // dropping Validator 4's own ACCEPT / FINISH frames.
    let mut pruned = n.stored_state();
    assert!(pruned.slots_with_valid_value.contains(&1));
    pruned
        .stored_frames
        .retain(|raw| parse(raw).unwrap().sender != ids[4]);
    let (recovered, _) = restore(4, &pruned).unwrap();
    assert_eq!(recovered.ratified().get(&1), Some(&va));
    assert_eq!(recovered.slot_state().applied_through, 1);
    assert!(recovered.stored_state().slots_with_valid_value.contains(&1));
}

#[test]
fn cob_19_pruned_ready_on_final_listed_slot_recovers_cleanly() {
    let a = fee(1, START, 1);
    let da = a.digest().unwrap();
    let va = val(&a, STEP);

    let mut n = node(0, uniform(0));
    ready_quorum(&mut n, &a);
    assert_eq!(n.pending(), &BTreeSet::from([(1, da)]));

    // Final block lists slot 1 before local ratification; COB-19 (4) prunes non-proof
    // INIT / ECHO / READY frames (including our own READY) while slot 1 is still in P.
    n.mark_block_final(STEP, [(1, va)]).unwrap();
    let mut pruned = n.stored_state();
    assert_eq!(pruned.pending, BTreeSet::from([(1, da)]));
    pruned.stored_frames.retain(|raw| {
        let msg = parse(raw).unwrap();
        !(msg.slot == 1 && matches!(msg.body, Init(_) | Echo { .. } | Ready { .. }))
    });
    let (recovered, _) = restore(0, &pruned).unwrap();
    assert_eq!(recovered.pending(), &BTreeSet::from([(1, da)]));
}

#[path = "sync_tests.rs"]
mod sync_tests;

#[test]
fn cob_11_validator_limit_allows_replacement_and_removal_at_capacity() {
    use ValidatorAction::*;
    let mut g = genesis();
    g.initial_validators = (0..255u8)
        .map(|i| {
            let mut pk = six().public[2];
            pk[0] = i;
            let mut bridge = [1u8; 64];
            bridge[0] = i;
            (
                super::wire::ValidatorId([i; 32]),
                ValidatorKeys::new(pk, bridge),
            )
        })
        .collect();
    let build =
        |config| SlotsEngine::new(uniform(0), &six().keys[0], &six().public, config, &|_| true);
    let n = build(g.clone()).unwrap();
    let existing = *g.initial_validators.keys().next().unwrap();
    let new = six().ids[5];
    let eligible =
        |id, action| n.eligible(&change(1, START, AmendmentBody::Validator { id, action }));
    assert_eq!(n.slot_state().validators.len(), 255);
    assert!(!eligible(
        new,
        Add {
            block_key: Box::new(six().public[3]),
            bridge_key: [0xee; 64],
        }
    ));
    assert!(eligible(
        existing,
        Replace {
            block_key: Box::new(six().public[3]),
            bridge_key: [0xee; 64],
        }
    ));
    assert!(eligible(existing, Remove));
    g.initial_validators
        .insert(new, ValidatorKeys::new(six().public[3], [0xee; 64]));
    assert!(matches!(build(g), Err(Error::InvalidGenesis)));
}

#[test]
fn known_text_for_another_slot_makes_echo_and_ready_local_no_ops() {
    let a = fee(1, START, 1);
    let digest = a.digest().unwrap();
    let proposer = six().ids[1];
    let mut n = node(0, uniform(0));
    n.receive(&frame(1, 1, Init(a))).unwrap();
    let before = n.stored_state();
    let counts = n.buffered_counts();
    for body in [
        Echo {
            proposer,
            amendment_digest: digest,
        },
        Ready {
            proposer,
            amendment_digest: digest,
        },
    ] {
        for peer in 1..=5 {
            assert!(n.receive(&frame(peer, 2, body.clone())).unwrap().is_empty());
        }
    }
    assert_eq!(n.buffered_counts(), counts);
    assert_eq!(n.stored_state(), before);
    assert!(!n.accepted(Ballot {
        proposer,
        slot: 2,
        amendment_digest: digest
    }));
    assert!(n.pending().is_empty());
}

#[test]
fn withdrawing_the_only_text_allows_refetch_reproposal_and_pruning_a_different_winner() {
    let a = fee(1, START, 1);
    let d = a.digest().unwrap();
    let mut n = node(0, uniform(0));
    n.operator_yes(a.clone()).unwrap();
    assert_eq!(n.amendment(d), Some(&a));
    n.operator_withdraw_yes(d).unwrap();
    assert_eq!(n.amendment(d), None);
    let mut retry = restore(0, &n.stored_state()).unwrap().0;
    for i in 1..=2 {
        retry
            .receive(&frame(
                i,
                1,
                Echo {
                    proposer: six().ids[1],
                    amendment_digest: d,
                },
            ))
            .unwrap();
    }
    assert!(retry.missing_amendment_requests().contains_key(&d));
    retry.receive(&frame(1, 0, Amendment(a.clone()))).unwrap();
    retry.operator_yes(a.clone()).unwrap();
    retry.operator_withdraw_yes(d).unwrap();
    assert_eq!(retry.amendment(d), Some(&a));
    assert_eq!(codes(&retry.propose(a.clone()).unwrap()), [1]);
    retry.operator_yes(a.clone()).unwrap();
    retry.operator_withdraw_yes(d).unwrap();
    assert_eq!(retry.amendment(d), Some(&a));

    let b = fee(1, START, 2);
    let winner = val(&b, STEP);
    n.propose(b).unwrap();
    proof(&mut n, 1, winner);
    n.mark_block_final(STEP, [(1, winner)]).unwrap();
    n.prune_finalized().unwrap();
    let (restored, _) = restore(0, &n.stored_state()).unwrap();
    assert!(restored.is_pruned(1));
    assert_eq!(restored.amendment(d), None);
    assert_eq!(restored.slot_state().settings["fee"], 2);
}

#[test]
fn late_finishes_before_ratification_survive_replay_and_pruning() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 2);
    let v = val(&a, STEP);
    n.propose(a).unwrap();
    let value_finish = ValueFinish { round: 0, value: v };
    for body in [finish(true), value_finish.clone()] {
        for i in 1..=4 {
            n.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    // Both quorums are complete. Only validity is missing.
    assert_eq!(
        n.value_run(1).unwrap().question(0).unwrap().output(),
        Some(true)
    );
    assert!(n.ratified().is_empty());
    let late = [frame(5, 1, finish(true)), frame(5, 1, value_finish)];
    for f in &late {
        let before = n.stored_messages().len();
        for _ in 0..2 {
            assert!(n.receive(f).unwrap().is_empty());
        }
        assert_eq!(&n.stored_messages()[before..], std::slice::from_ref(f));
    }
    let (mut n, _) = restore(0, &n.stored_state()).unwrap();
    assert!(n.ratified().is_empty());
    for i in 1..=4 {
        n.receive(&frame(i, 1, accept(v))).unwrap();
    }
    assert_eq!(n.ratified()[&1], v);
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    n.prune_finalized().unwrap();
    let (n, _) = restore(0, &n.stored_state()).unwrap();
    assert!(n.is_pruned(1));
    let proof = n.slot_proof(1).unwrap();
    for f in late {
        assert_eq!(
            proof.frames.iter().filter(|&stored| *stored == f).count(),
            1
        );
    }
    assert!(proof.keys.contains_key(&six().ids[5]));
}

fn cont_values(d: Digest, count: usize) -> impl Iterator<Item = Value> {
    (1..=count as u64).map(move |i| Value {
        amendment_digest: d,
        time: i * STEP,
    })
}

#[test]
fn speculative_storage_bounds_future_elect_and_cont_by_original_signer_across_restart() {
    let mut n = node(0, uniform(0));
    let signer = six().ids[LIAR];
    let limit = MAX_SPECULATIVE_BYTES_PER_SIGNER;
    let value = val(&fee(9, START, 1), STEP);
    let elect = |round| frame(LIAR, 9, ValueElect { round, value });
    let width = elect(0).len() - 4;
    let fixed = chain().encode().len() + 49 + ML_DSA_87_SIGNATURE_BYTES;
    // Three nested, unsupported CONTs. Choose lengths leaving exactly 46
    // ELECTs of room, accounting for every signature but no length prefix.
    let total = (limit - 46 * width - 2 * fixed) / 56;
    let mut used = 0;
    for (i, size) in [total / 2 - 1, total - (total / 2 - 1), total]
        .into_iter()
        .enumerate()
    {
        // The third set adds over half a million distinct new digests.
        // None of them should appear in the text fetch index.
        let mut values: Vec<_> = cont_values(START, size).collect();
        if i == 2 {
            for (j, v) in values[total / 2 + 2..].iter_mut().enumerate() {
                v.amendment_digest.0[0] += 1;
                v.amendment_digest.0[1..9].copy_from_slice(&(j as u64).to_be_bytes());
            }
        }
        let cont = frame(LIAR, 1, ValueCont { round: 0, values });
        assert!(n.receive(&cont).unwrap().is_empty());
        if i < 2 {
            used += cont.len() - 4;
        }
        assert_eq!(n.speculative_bytes(signer), used);
    }
    assert_eq!(n.stored_messages().len(), 2);
    assert_eq!(n.buffered_counts(), (1, 0, 1));
    for r in 0..1500 {
        let f = elect(r);
        assert!(n.receive(&f).unwrap().is_empty());
        if r < 46 {
            used += width;
        }
        assert_eq!(n.speculative_bytes(signer), used);
    }
    assert_eq!(used, limit);
    assert_eq!(n.stored_messages().len(), 48);
    assert_eq!(n.buffered_counts(), (2, 0, 2));
    let run = n.value_run(9).unwrap();
    assert!(run.question(45).is_some());
    assert!(run.question(46).is_none());
    assert!(run.values(1499).is_none());
    let mut stored = n.stored_state();
    stored.stored_frames.reverse();
    stored.stored_frames.push(elect(0));
    drop(n);
    let (mut n, _) = restore(0, &stored).unwrap();
    assert_eq!(n.speculative_bytes(signer), limit);
    assert_eq!(n.stored_messages().len(), 48);
    let excess = elect(1500);
    assert!(n.drops_future_gossip(six().ids[1], &excess));
    assert!(n.receive(&excess).unwrap().is_empty());
    assert_eq!(n.stored_messages().len(), 48);
    assert!(n.value_run(9).unwrap().values(1500).is_none());
    let other = frame(1, 9, ValueElect { round: 1500, value });
    n.receive(&other).unwrap();
    assert_eq!(n.speculative_bytes(six().ids[1]), width);
    assert_eq!(n.speculative_bytes(signer), limit);

    // The full signer still has room for every CHECK through the inclusive
    // two-minute boundary, even with an unsupported pair.
    let now = 2 * STEP;
    n.advance_time(now);
    let checks = [now, now + STEP, now + MAX_FUTURE_CHECK_MS]
        .map(|time| frame(LIAR, 0, check(time, &[(1, invented(1))])));
    for f in &checks {
        assert!(!n.drops_future_gossip(six().ids[1], f));
        n.receive(f).unwrap();
    }
    let beyond = frame(LIAR, 0, check(now + MAX_FUTURE_CHECK_MS + STEP, &[]));
    assert!(n.drops_future_gossip(six().ids[1], &beyond));
    n.receive(&beyond).unwrap();
    let verify_window = |engine: &SlotsEngine<'_>| {
        assert_eq!(engine.speculative_bytes(signer), limit);
        for f in &checks {
            assert!(engine.stored_messages().contains(f));
        }
        assert!(!engine.stored_messages().contains(&beyond));
    };
    verify_window(&n);
    n.mark_block_final(STEP, []).unwrap();
    n.prune_finalized().unwrap();
    verify_window(&n);
    let (restored, _) = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &[],
        &n.stored_state(),
        &|_| true,
        now,
    )
    .unwrap();
    verify_window(&restored);
}

#[test]
fn speculative_budget_releases_on_support_round_slot_and_prune() {
    let mut n = node(0, uniform(0));
    let signer = six().ids[1];
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    let init = frame(1, 1, Init(a.clone()));
    n.receive(&init).unwrap();
    n.receive(&init).unwrap();
    assert_eq!(n.speculative_bytes(signer), init.len() - 4);
    n.operator_yes(a.clone()).unwrap();
    // Our ECHO alone does not reach t + 1 in this run.
    assert_eq!(n.speculative_bytes(signer), init.len() - 4);
    n.receive(&frame(
        2,
        1,
        Echo {
            proposer: signer,
            amendment_digest: v.amendment_digest,
        },
    ))
    .unwrap();
    assert_eq!(n.speculative_bytes(signer), 0);
    n.operator_withdraw_yes(v.amendment_digest).unwrap();
    assert_eq!(n.speculative_bytes(signer), 0);
    let elect = frame(1, 1, ValueElect { round: 0, value: v });
    n.receive(&elect).unwrap();
    assert_eq!(n.speculative_bytes(signer), elect.len() - 4);
    for i in 1..=4 {
        n.receive(&frame(i, 1, accept(v))).unwrap();
    }
    assert_eq!(n.speculative_bytes(signer), 0);
    let next = frame(1, 1, ValueElect { round: 1, value: v });
    n.receive(&next).unwrap();
    assert_eq!(n.speculative_bytes(signer), next.len() - 4);
    for i in 1..=4 {
        n.receive(&frame(i, 1, ValueInit { round: 1, value: v }))
            .unwrap();
    }
    assert_eq!(n.value_run(1).unwrap().current_round(), 1);
    assert_eq!(n.speculative_bytes(signer), 0);
    let aux = frame(
        1,
        2,
        BinaryAux {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
    );
    n.receive(&aux).unwrap();
    let future = frame(
        1,
        1,
        BinaryInit {
            cob10_round: 0,
            round: 5,
            bit: true,
        },
    );
    n.receive(&future).unwrap();
    assert_eq!(n.speculative_bytes(signer), aux.len() + future.len() - 8);
    proof(&mut n, 1, v);
    // The old slot's non-proof votes are no longer current. The AUX
    // still lacks a confirmed bit, even though slot 2 is now open.
    let old_init = frame(1, 1, ValueInit { round: 1, value: v });
    let charged = [&init, &elect, &next, &old_init, &future, &aux];
    assert_eq!(
        n.speculative_bytes(signer),
        charged.iter().map(|f| f.len() - 4).sum::<usize>()
    );
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    n.prune_finalized().unwrap();
    assert_eq!(n.speculative_bytes(signer), aux.len() - 4);
    assert!(n.is_pruned(1));
}

#[test]
fn full_speculative_budget_still_admits_proofs_current_votes_and_a_maximum_cont() {
    // A seven-byte chain ID makes the largest CONT exactly 64 MiB.
    let mut view = uniform(0);
    view.chain = super::wire::Chain::new("portion", [7; 48], 2).unwrap();
    let mut a = fee(1, START, 1);
    a.chain = view.chain.clone();
    let v = val(&a, STEP);
    let signed = |i: usize, slot, body| {
        Message {
            chain: a.chain.clone(),
            sender: six().ids[i],
            slot,
            body,
        }
        .encode(Some(&six().keys[i]))
        .unwrap()
    };
    let limit = MAX_SPECULATIVE_BYTES_PER_SIGNER;
    let fixed = a.chain.encode().len() + 49 + ML_DSA_87_SIGNATURE_BYTES;
    let values = || cont_values(v.amendment_digest, (limit - fixed) / 56);
    // Use a one-holder commitment so the same signer can supply a
    // verified SHARE and COIN even after filling its budget exactly.
    let secret =
        postfiat_crypto_provider::cobalt_coin::CoinSecretShare::from_bytes(&[1; 32]).unwrap();
    let public_key = CoinKey::coefficient(secret.public_key().unwrap()).unwrap();
    let subset = subset(&[six().ids[LIAR]], 0, 1);
    let subset_digest = subset.digest(&view.chain);
    let mut config = genesis();
    config.initial_coin_subsets = BTreeMap::from([(public_key.clone(), vec![subset.clone()])]);
    let spec = coin::CoinKeySpec {
        dealer: six().ids[0],
        public_key: public_key.clone(),
        subsets: BTreeMap::from([(
            subset_digest,
            coin::CoinSubsetSpec {
                subset,
                commitment: vec![public_key.clone()],
            },
        )]),
    };
    config.initial_coin_keys = BTreeSet::from([(spec.dealer, public_key.clone())]);
    let mut n = SlotsEngine::new(
        view,
        &six().keys[0],
        &six().public,
        config,
        &super::wire::check_cobalt_coin_key,
    )
    .unwrap();
    n.attach_coin_book(vec![spec], Default::default()).unwrap();
    let coins = |tag: Digest| {
        let signature = secret.sign_tag(&tag.0).unwrap();
        [
            Share {
                tag,
                public_key: public_key.clone(),
                subset_digest,
                place: 1,
                share: signature,
            },
            Coin {
                tag,
                public_key: public_key.clone(),
                signature,
            },
        ]
    };
    let current = Digest::coin_tag(&a.chain, 1, 0, Some(0));
    n.propose(a.clone()).unwrap();
    let signer = six().ids[LIAR];
    let full = signed(
        LIAR,
        9,
        ValueCont {
            round: 0,
            values: values().collect(),
        },
    );
    assert_eq!(full.len(), limit + 4);
    n.receive(&full).unwrap();
    assert_eq!(n.speculative_bytes(signer), limit);
    drop(full);
    // Start shares and excess future coins still cost a gossip point.
    let [start, _] = coins(Digest::start_tag(&a.chain, &public_key));
    for (k, body) in [(0, start)].into_iter().chain(
        [
            (1, current),
            (1, Digest::coin_tag(&a.chain, 1, 0, None)),
            (9, Digest::coin_tag(&a.chain, 9, 0, Some(0))),
        ]
        .into_iter()
        .flat_map(|(k, tag)| coins(tag).map(|body| (k, body))),
    ) {
        let f = signed(LIAR, k, body);
        assert!(!n.drops_future_gossip(six().ids[1], &f));
        let checked = n.check_coin_gossip(&f).unwrap();
        assert!(n.receive_checked(&f, checked).unwrap().is_empty());
        assert_eq!(n.stored_messages().len(), 2);
        assert_eq!(n.speculative_bytes(signer), limit);
    }
    for body in [
        Init(a.clone()),
        Echo {
            proposer: signer,
            amendment_digest: v.amendment_digest,
        },
        Ready {
            proposer: signer,
            amendment_digest: v.amendment_digest,
        },
        ValueInit { round: 2, value: v },
        ValueInit { round: 1, value: v },
        ValueFinish {
            round: 10,
            value: v,
        },
        finish(false),
        accept(v),
        ValueElect { round: 0, value: v },
        ValueCont {
            round: 0,
            values: vec![v],
        },
        BinaryInit {
            cob10_round: 1,
            round: 0,
            bit: false,
        },
        BinaryAux {
            cob10_round: 0,
            round: 1,
            bit: false,
        },
        BinaryConf {
            cob10_round: 0,
            round: 1,
            set: BitSet::Zero,
        },
    ] {
        let f = signed(LIAR, 1, body);
        assert!(n.drops_future_gossip(six().ids[1], &f));
        assert!(n.receive(&f).unwrap().is_empty());
        assert_eq!(n.stored_messages().len(), 2);
    }
    assert!(n.value_run(1).is_none());
    assert_eq!(n.buffered_counts(), (2, 0, 0));
    n.operator_yes(a.clone()).unwrap();
    for i in 1..=4 {
        n.receive(&signed(i, 1, accept(v))).unwrap();
    }
    assert!(n.is_valid(1, v));
    for i in 1..=4 {
        n.receive(&signed(
            i,
            1,
            Echo {
                proposer: signer,
                amendment_digest: v.amendment_digest,
            },
        ))
        .unwrap();
        n.receive(&signed(i, 1, ValueElect { round: 0, value: v }))
            .unwrap();
        n.receive(&signed(i, 1, ValueFinish { round: 0, value: v }))
            .unwrap();
        n.receive(&signed(
            i,
            1,
            BinaryInit {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        ))
        .unwrap();
    }
    for (slot, body) in [
        (0, check(STEP, &[])),
        (1, Init(a.clone())),
        (
            1,
            Echo {
                proposer: signer,
                amendment_digest: v.amendment_digest,
            },
        ),
        (
            1,
            Ready {
                proposer: signer,
                amendment_digest: v.amendment_digest,
            },
        ),
        (1, ValueElect { round: 0, value: v }),
        (1, ValueInit { round: 1, value: v }),
        (
            1,
            BinaryInit {
                cob10_round: 0,
                round: 1,
                bit: true,
            },
        ),
        (
            1,
            BinaryAux {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        ),
        (
            1,
            BinaryConf {
                cob10_round: 0,
                round: 0,
                set: BitSet::One,
            },
        ),
    ] {
        let f = signed(LIAR, slot, body);
        assert!(
            !n.drops_future_gossip(signer, &f),
            "{:?}",
            parse(&f).unwrap().body
        );
        n.receive(&f).unwrap();
        assert!(n.stored_messages().contains(&f));
        assert_eq!(n.speculative_bytes(signer), limit);
    }
    for body in [
        BinaryAux {
            cob10_round: 0,
            round: 0,
            bit: true,
        },
        BinaryConf {
            cob10_round: 0,
            round: 0,
            set: BitSet::One,
        },
    ] {
        for i in 1..=4 {
            n.receive(&signed(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(n.awaiting_binary_coins(1), [(0, 0)]);
    for body in coins(current) {
        let f = signed(LIAR, 1, body);
        assert!(!n.drops_future_gossip(signer, &f));
        let checked = n.check_coin_gossip(&f).unwrap();
        n.receive_checked(&f, checked).unwrap();
        assert!(n.stored_messages().contains(&f));
        assert_eq!(n.speculative_bytes(signer), limit);
    }
    n.tick(STEP).unwrap();
    assert_eq!(n.speculative_bytes(six().ids[0]), 0);
    for body in [finish(true), ValueFinish { round: 0, value: v }] {
        for i in 1..=4 {
            n.receive(&signed(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(n.ratified()[&1], v);
    for body in [accept(v), finish(true), ValueFinish { round: 0, value: v }] {
        let f = signed(LIAR, 1, body);
        n.receive(&f).unwrap();
        assert!(n.slot_proof(1).unwrap().frames.contains(&f));
    }
    assert_eq!(n.speculative_bytes(signer), limit);

    // Populate the validity index directly instead of signing millions
    // of ACCEPTs. The actual max-size frame takes the full receive path.
    n.seed_valid_values(2, values());
    let current = signed(
        LIAR,
        2,
        ValueCont {
            round: 0,
            values: values().collect(),
        },
    );
    assert_eq!(current.len(), limit + 4);
    n.receive(&current).unwrap();
    assert_eq!(n.stored_messages().last().map(Vec::len), Some(limit + 4));
    assert_eq!(n.speculative_bytes(signer), limit);
}

// A real future CONT leaves room for twelve small votes. Exercise both
// sides of the production cap without staging thousands of growing maps.
pub(super) fn near_limit(n: &mut SlotsEngine<'_>) {
    let fixed = chain().encode().len() + 49 + ML_DSA_87_SIGNATURE_BYTES;
    let count = (MAX_SPECULATIVE_BYTES_PER_SIGNER - 60_000 - fixed) / 56;
    let f = frame(
        LIAR,
        9,
        ValueCont {
            round: 0,
            values: cont_values(START, count).collect(),
        },
    );
    assert!(n.receive(&f).unwrap().is_empty());
    assert_eq!(n.speculative_bytes(six().ids[LIAR]), f.len() - 4);
}

pub(super) fn assert_full(n: &SlotsEngine<'_>) {
    let bytes = n.speculative_bytes(six().ids[LIAR]);
    assert!(bytes <= MAX_SPECULATIVE_BYTES_PER_SIGNER);
    assert!(MAX_SPECULATIVE_BYTES_PER_SIGNER - bytes < ML_DSA_87_SIGNATURE_BYTES);
    assert_eq!(
        n.stored_messages()
            .iter()
            .map(|f| f.len() - 4)
            .sum::<usize>(),
        bytes
    );
}

pub(super) fn invented(i: u32) -> Digest {
    let mut digest = START;
    digest.0[..4].copy_from_slice(&i.to_be_bytes());
    digest
}

// Sign independent batches in parallel, then deliver all 15,000 distinct
// frames in index order. The engine itself always runs on one thread.
pub(super) fn signed_flood(make: impl Fn(u32) -> MessageBody + Sync) -> Vec<Vec<u8>> {
    let sign = |start| {
        (start..start + 7_500)
            .map(|i| frame(LIAR, 1, make(i)))
            .collect::<Vec<_>>()
    };
    std::thread::scope(|scope| {
        let second = scope.spawn(|| sign(7_500));
        let mut frames = sign(0);
        frames.extend(second.join().unwrap());
        frames
    })
}

#[test]
fn speculative_broadcast_flood_needs_support_for_the_exact_proposer() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 2);
    let v = val(&a, STEP);
    n.operator_yes(a.clone()).unwrap();
    near_limit(&mut n);
    let amendment_digest = v.amendment_digest;
    for f in signed_flood(|i| {
        let proposer = super::wire::ValidatorId(invented(i).0[..32].try_into().unwrap());
        if i % 2 == 0 {
            Echo {
                proposer,
                amendment_digest,
            }
        } else {
            Ready {
                proposer,
                amendment_digest,
            }
        }
    }) {
        assert!(n.receive(&f).unwrap().is_empty());
    }
    assert_full(&n);
    assert_eq!(n.envelope_counts(1), (12, 0));
    assert_eq!(n.stored_messages().len(), 13);
    // Weak ECHO support (t + 1 < q) does NOT exempt READY (COB-7 requires strong ECHO or weak READY).
    let weak_proposer = super::wire::ValidatorId(invented(99_999).0[..32].try_into().unwrap());
    for i in [1, 2] {
        n.receive(&frame(
            i,
            1,
            Echo {
                proposer: weak_proposer,
                amendment_digest,
            },
        ))
        .unwrap();
    }
    let weak_ready = frame(
        LIAR,
        1,
        Ready {
            proposer: weak_proposer,
            amendment_digest,
        },
    );
    assert!(n.receive(&weak_ready).unwrap().is_empty());
    assert!(!n.stored_messages().contains(&weak_ready));
    let honest = frame(1, 1, Init(a));
    n.receive(&honest).unwrap();
    assert!(n.stored_messages().contains(&honest));
    proof(&mut n, 1, v);
    assert_eq!(n.ratified()[&1], v);
}

#[test]
fn speculative_far_finish_flood_stays_bounded_and_admits_honest() {
    let mut n = node(0, uniform(0));
    near_limit(&mut n);
    let signer = six().ids[LIAR];
    let finishes = signed_flood(|i| {
        let far = u32::MAX - i;
        if i % 2 == 0 {
            ValueFinish {
                round: far,
                value: Value {
                    amendment_digest: invented(i),
                    time: STEP,
                },
            }
        } else {
            BinaryMessage::Finish { bit: i % 4 == 1 }.into_body(far)
        }
    });
    for f in finishes {
        n.receive(&f).unwrap();
    }
    assert_full(&n);
    assert_eq!(n.stored_messages().len(), 13);
    let (inits, finishes_v, finishes_b) = n.value_run(1).unwrap().buffered_votes(signer);
    assert_eq!(inits, 0);
    assert_eq!(finishes_v + finishes_b, 12);
    let value = val(&fee(1, START, 4), STEP);
    let honest = frame(1, 1, ValueInit { round: 1, value });
    n.receive(&honest).unwrap();
    assert_eq!(n.stored_messages().last(), Some(&honest));
    proof(&mut n, 1, value);
    assert_eq!(n.ratified()[&1], value);
}

#[test]
fn speculative_init_and_finish_flood_stays_bounded_across_restart() {
    let mut n = node(0, uniform(0));
    near_limit(&mut n);
    let signer = six().ids[LIAR];
    let invented_value = |i| Value {
        amendment_digest: invented(i),
        time: STEP,
    };
    let inits = signed_flood(|i| ValueInit {
        round: 1,
        value: invented_value(i),
    });
    for (i, f) in (0u32..).zip(inits) {
        n.receive(&f).unwrap();
        if i % 1_000 < 8 {
            let value = invented_value(i);
            let far = u32::MAX - i;
            n.receive(&frame(LIAR, 1, ValueFinish { round: far, value }))
                .unwrap();
            n.receive(&frame(
                LIAR,
                1,
                BinaryMessage::Finish { bit: true }.into_body(far),
            ))
            .unwrap();
        }
        if i == 7_499 {
            assert_full(&n);
            let used = n.speculative_bytes(signer);
            let mut snapshot = n.stored_state();
            snapshot.stored_frames.reverse();
            drop(n);
            (n, _) = restore(0, &snapshot).unwrap();
            assert_eq!(n.speculative_bytes(signer), used);
        }
    }
    assert_full(&n);
    assert_eq!(n.stored_messages().len(), 13);
    assert_eq!(n.value_run(1).unwrap().buffered_votes(signer), (4, 4, 4));
    assert_eq!(n.buffered_counts().2, 5);
    let value = val(&fee(1, START, 3), STEP);
    let honest = frame(1, 1, ValueInit { round: 1, value });
    n.receive(&honest).unwrap();
    assert_eq!(n.stored_messages().last(), Some(&honest));
    proof(&mut n, 1, value);
    assert_eq!(n.ratified()[&1], value);
}

#[test]
fn speculative_future_decision_is_not_a_ratified_proof() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let b = fee(2, a.digest().unwrap(), 2);
    let v = val(&b, 2 * STEP);
    proof(&mut n, 2, v);
    assert_eq!(n.value_run(2).unwrap().result(), Some((v, 0)));
    assert!(n.ratified().is_empty());
    let signer = six().ids[LIAR];
    let mut bytes = 0;
    for body in [accept(v), finish(true), ValueFinish { round: 0, value: v }] {
        let f = frame(LIAR, 2, body);
        n.receive(&f).unwrap();
        bytes += f.len() - 4;
        assert_eq!(n.speculative_bytes(signer), bytes);
    }
    proof(&mut n, 1, val(&a, STEP));
    assert_eq!(n.ratified()[&2], v);
    assert_eq!(n.speculative_bytes(signer), 0);
    let losing = frame(LIAR, 2, accept(val(&b, 3 * STEP)));
    n.receive(&losing).unwrap();
    assert_eq!(n.speculative_bytes(signer), losing.len() - 4);
}

#[test]
fn speculative_open_slot_reclaims_only_its_signers_unpruned_non_proofs() {
    let mut n = node(0, uniform(0));
    let signer = six().ids[4];
    let a = fee(1, START, 1);
    let b = fee(2, a.digest().unwrap(), 2);
    let first = val(&a, STEP);
    let second = val(&b, 2 * STEP);
    // The peer's INIT is the only copy of the first winning text.
    let init = frame(4, 1, Init(a.clone()));
    n.receive(&init).unwrap();
    proof(&mut n, 1, first);
    let other = frame(2, 1, accept(val(&a, 3 * STEP)));
    n.receive(&other).unwrap();
    n.propose(b).unwrap();

    // Fill the exact production limit with signed, non-proof votes. Use
    // ELECTs to cover the remainder modulo the width of a CONT value.
    let limit = MAX_SPECULATIVE_BYTES_PER_SIGNER;
    let fixed = chain().encode().len() + 49 + ML_DSA_87_SIGNATURE_BYTES;
    let elect = |round| {
        frame(
            4,
            2,
            ValueElect {
                round,
                value: second,
            },
        )
    };
    let width = elect(1).len() - 4;
    // Leave room for the proof votes until the decision makes them free.
    let echoes = [1, 2, 3].map(|i| {
        frame(
            4,
            2,
            Echo {
                proposer: six().ids[i],
                amendment_digest: second.amendment_digest,
            },
        )
    });
    let room = limit - n.speculative_bytes(signer) - fixed - 3 * (echoes[0].len() - 4);
    let count = (0..56)
        .find(|i| (room - i * width).is_multiple_of(56))
        .unwrap();
    for round in 1..=count {
        n.receive(&elect(round as u32)).unwrap();
    }
    n.receive(&frame(
        4,
        2,
        ValueCont {
            round: 0,
            values: cont_values(START, (room - count * width) / 56).collect(),
        },
    ))
    .unwrap();
    proof(&mut n, 2, second);
    assert_eq!(n.lowest_unratified_slot(), 3);
    for f in echoes {
        n.receive(&f).unwrap();
    }
    assert_eq!(n.speculative_bytes(signer), limit);
    let proofs = [1, 2].map(|k| n.slot_proof(k).unwrap());
    assert!(proofs.iter().all(|p| p.keys.contains_key(&signer)));
    let revision = n.log_revision();
    let vote = ValueCont {
        round: 0,
        values: vec![val(&fee(3, second.amendment_digest, 3), 3 * STEP)],
    };
    let future = frame(4, 4, vote.clone());
    assert!(n.drops_future_gossip(signer, &future));
    n.receive(&future).unwrap();
    let current = frame(4, 3, vote);
    let mut invalid = current.clone();
    *invalid.last_mut().unwrap() ^= 1;
    assert!(n.receive(&invalid).is_err());
    assert_eq!(n.log_revision(), revision);
    assert_eq!(n.speculative_bytes(signer), limit);
    assert!(!n.drops_future_gossip(signer, &current));
    n.receive(&current).unwrap();
    assert_eq!(n.log_revision(), revision + 1);
    let (restored, _) = restore(0, &n.stored_state()).unwrap();
    for engine in [&n, &restored] {
        assert_eq!(engine.speculative_bytes(signer), current.len() - 4);
        assert!(engine.stored_messages().contains(&current));
        assert!(engine.stored_messages().contains(&other));
        assert!(!engine.stored_messages().contains(&init));
        assert_eq!(engine.amendment(first.amendment_digest), Some(&a));
        assert_eq!(engine.slot_state().applied_through, 2);
        for p in &proofs {
            assert!(!engine.is_pruned(p.slot));
            assert_eq!(engine.slot_proof(p.slot).as_ref(), Some(p));
        }
    }
}

#[test]
fn reserved_future_check_survives_prune_between_ticks() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let v = val(&a, STEP);
    n.propose(a).unwrap();
    proof(&mut n, 1, v);
    n.tick(STEP).unwrap();
    let signer = six().ids[5];
    let current = frame(5, 0, check(2 * STEP, &[(1, v.amendment_digest)]));
    n.receive(&current).unwrap();
    assert_eq!(n.speculative_bytes(signer), 0);
    n.mark_block_final(STEP, [(1, v)]).unwrap();
    n.prune_finalized().unwrap();
    assert!(n.is_pruned(1));
    assert_eq!(n.last_own_check_time(), Some(STEP));
    assert!(n.stored_messages().contains(&current));
    assert_eq!(n.speculative_bytes(signer), 0);
}

#[test]
fn speculative_fetched_amendment_keeps_weak_support_after_restart() {
    let mut n = node(0, uniform(0));
    let a = fee(1, START, 1);
    let d = a.digest().unwrap();
    // Two different kinds of mention, neither a broadcast acceptance nor
    // a valid value. The third signer supplies just the requested text.
    n.receive(&frame(
        1,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: d,
        },
    ))
    .unwrap();
    n.receive(&frame(2, 1, accept(val(&a, STEP)))).unwrap();
    assert!(n.missing_amendment_requests().contains_key(&d));
    let fetched = frame(3, 0, Amendment(a.clone()));
    n.receive(&fetched).unwrap();
    let signer = six().ids[3];
    assert_eq!(n.speculative_bytes(signer), 0);
    let mut stored = n.stored_state();
    stored.stored_frames.reverse();
    let (restored, due) = restore(0, &stored).unwrap();
    assert!(due.is_empty());
    assert!(restored.stored_messages().contains(&fetched));
    assert_eq!(restored.amendment(d), Some(&a));
    assert_eq!(restored.speculative_bytes(signer), 0);
    assert!(restored.missing_amendment_requests().is_empty());
}

#[test]
fn check_reservation_includes_unsupported_pairs_through_the_full_window() {
    let mut n = node(0, uniform(0));
    n.advance_time(STEP);
    let signer = six().ids[LIAR];
    let pairs = [(1, invented(1)), (1, invented(2))];
    for offset in [0, STEP, MAX_FUTURE_CHECK_MS, MAX_FUTURE_CHECK_MS + STEP] {
        let f = frame(LIAR, 0, check(STEP + offset, &pairs));
        n.receive(&f).unwrap();
        assert_eq!(
            n.stored_messages().contains(&f),
            offset <= MAX_FUTURE_CHECK_MS
        );
        assert_eq!(n.speculative_bytes(signer), 0);
    }
}

#[test]
fn stage_rollback_restores_all_state_on_signing_and_validation_errors() {
    let mut wrong = signature::keygen_from_seed(MlDsa87, &[42; 32]).unwrap();
    wrong.public_key.clone_from(&six().keys[0].public_key);

    // 1. Failing signer in SlotsEngine::stage across propose, operator_yes,
    //    tick_batch, receive (ECHO->READY, CHECK->ACCEPT, ACCEPT->ValueElect,
    //    ValueCont->BinaryInit), and deliver_binary_coin / deliver_value_coin.
    let valid_engine = node(0, uniform(0));
    let base_state = valid_engine.stored_state();
    let (mut n, due) =
        SlotsEngine::from_stored_state(genesis(), &wrong, &six().public, &base_state, &|_| true)
            .unwrap();
    assert!(due.is_empty());
    n.advance_time(STEP * 20);

    let a = fee(1, START, 1);
    let ad = a.digest().unwrap();
    let b_amend = fee(1, START, 2);
    let va = val(&a, STEP);
    let vb = val(&b_amend, STEP);

    // propose failure rolls back broadcast, texts, mentioners, pending, frames.
    let before = n.stored_state();
    assert!(matches!(n.propose(a.clone()), Err(Error::Signature(_))));
    assert_eq!(n.stored_state(), before);
    n.assert_speculation_consistent();

    // tick_batch failure rolls back checks, last_check_t, used_through, frames.
    assert!(matches!(n.tick_batch(STEP, 4), Err(Error::Signature(_))));
    assert_eq!(n.stored_state(), before);
    n.assert_speculation_consistent();

    // WrongAmendment leaves state intact.
    assert_eq!(
        n.receive(&frame(1, 0, Amendment(a.clone()))),
        Err(Error::WrongAmendment)
    );
    assert_eq!(n.stored_state(), before);
    n.assert_speculation_consistent();

    // Receive 1st INIT (no local send -> succeeds), then operator_yes triggers
    // ECHO signing which fails -> rolls back yeses, requested, broadcast!
    n.receive(&frame(1, 1, Init(a.clone()))).unwrap();
    n.assert_speculation_consistent();
    let before_yes = n.stored_state();
    assert!(matches!(
        n.operator_yes(a.clone()),
        Err(Error::Signature(_))
    ));
    assert_eq!(n.stored_state(), before_yes);
    assert!(!n.supports(&a));
    n.assert_speculation_consistent();

    // Receive 4 ECHOs (below q=5 -> no READY send -> ok), then 5th ECHO reaches
    // strong ECHO support -> READY signing fails -> rolls back ECHO + mentioner!
    for peer in [1, 2, 3, 4] {
        n.receive(&frame(
            peer,
            1,
            Echo {
                proposer: six().ids[1],
                amendment_digest: ad,
            },
        ))
        .unwrap();
    }
    let before_ready = n.stored_state();
    assert!(matches!(
        n.receive(&frame(
            5,
            1,
            Echo {
                proposer: six().ids[1],
                amendment_digest: ad,
            }
        )),
        Err(Error::Signature(_))
    ));
    assert_eq!(n.stored_state(), before_ready);
    n.assert_speculation_consistent();

    // Receive 1 ACCEPT (no send -> ok), then 2nd ACCEPT hits weak support ->
    // triggers local ACCEPT signing which fails -> rolls back accepts + mentioner!
    n.receive(&frame(1, 1, accept(va))).unwrap();
    let before_accept = n.stored_state();
    assert!(matches!(
        n.receive(&frame(2, 1, accept(va))),
        Err(Error::Signature(_))
    ));
    assert_eq!(n.stored_state(), before_accept);
    n.assert_speculation_consistent();

    // Build a valid engine that is awaiting a binary coin, then restore with
    // `wrong` signer and fail deliver_binary_coin -> full rollback!
    let mut good = node(0, uniform(0));
    good.advance_time(STEP * 20);
    good.receive(&frame(1, 1, Init(a.clone()))).unwrap();
    good.receive(&frame(1, 1, Init(b_amend.clone()))).unwrap();
    for v in [va, vb] {
        for peer in 1..=5 {
            good.receive(&frame(peer, 1, accept(v))).unwrap();
        }
    }
    for peer in 1..=5 {
        good.receive(&frame(
            peer,
            1,
            ValueElect {
                round: 0,
                value: va,
            },
        ))
        .unwrap();
        good.receive(&frame(
            peer,
            1,
            ValueCont {
                round: 0,
                values: vec![va, vb],
            },
        ))
        .unwrap();
        good.receive(&frame(
            peer,
            1,
            BinaryMessage::Init {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        good.receive(&frame(
            peer,
            1,
            BinaryMessage::Aux {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        good.receive(&frame(
            peer,
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Zero,
            }
            .into_body(0),
        ))
        .unwrap();
    }
    assert_eq!(good.awaiting_binary_coins(1), vec![(0, 0)]);
    let saved = good.stored_state();
    let (mut broken, _) =
        SlotsEngine::from_stored_state(genesis(), &wrong, &six().public, &saved, &|_| true)
            .unwrap();
    let before_coin = broken.stored_state();
    assert!(matches!(
        broken.deliver_binary_coin(1, 0, 0, false),
        Err(Error::Signature(_))
    ));
    assert_eq!(broken.stored_state(), before_coin);
    assert_eq!(broken.awaiting_binary_coins(1), vec![(0, 0)]);
    broken.assert_speculation_consistent();
}

#[test]
fn watched_speculation_index_matches_full_reclassification_across_all_families() {
    let mut n = node(0, uniform(0));
    n.advance_time(STEP * 100);
    let a = fee(1, START, 1);
    let b = fee(1, START, 2);
    let c = fee(1, START, 3);
    let ad = a.digest().unwrap();
    let bd = b.digest().unwrap();
    let cd = c.digest().unwrap();
    let va = val(&a, STEP);
    let vb = val(&b, STEP);
    let vc = val(&c, STEP);

    // 1. Speculative ECHO & READY waking on exact Ballot support.
    n.receive(&frame(
        1,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    ))
    .unwrap();
    assert!(n.speculative_bytes(six().ids[1]) > 0);
    n.assert_speculation_consistent();
    n.receive(&frame(
        2,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    ))
    .unwrap();
    assert_eq!(n.speculative_bytes(six().ids[1]), 0);
    n.assert_speculation_consistent();

    // 2. Speculative ACCEPT waking via weak ACCEPT support.
    n.receive(&frame(1, 1, accept(va))).unwrap();
    assert!(n.speculative_bytes(six().ids[1]) > 0);
    n.assert_speculation_consistent();
    n.receive(&frame(2, 1, accept(va))).unwrap();
    assert_eq!(n.speculative_bytes(six().ids[1]), 0);
    n.assert_speculation_consistent();

    // 3. Multi-value CONT with 3 unsupported values (va, vb, vc) + future-round
    //    ValueInit(round=2), ValueElect(round=1), ValueFinish(round=0), BinaryInit(0, 0),
    //    BinaryInit(0, 2), BinaryAux(0, 1), BinaryConf(0, 1), BinaryFinish(0).
    let mut vals = vec![va, vb, vc];
    vals.sort();
    n.receive(&frame(
        1,
        1,
        ValueCont {
            round: 0,
            values: vals.clone(),
        },
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        ValueInit {
            round: 2,
            value: va,
        },
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        ValueElect {
            round: 1,
            value: va,
        },
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        ValueFinish {
            round: 0,
            value: va,
        },
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        BinaryMessage::Init {
            round: 0,
            bit: false,
        }
        .into_body(0),
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        BinaryMessage::Init {
            round: 2,
            bit: false,
        }
        .into_body(0),
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        BinaryMessage::Aux {
            round: 1,
            bit: false,
        }
        .into_body(0),
    ))
    .unwrap();
    n.receive(&frame(
        1,
        1,
        BinaryMessage::Conf {
            round: 1,
            set: BitSet::Zero,
        }
        .into_body(0),
    ))
    .unwrap();
    n.receive(&frame(1, 1, finish(false))).unwrap();
    assert!(n.speculative_bytes(six().ids[1]) > 0);
    n.assert_speculation_consistent();

    // Make va, vb, vc valid one by one -> watches step through each value in CONT!
    for v in [va, vb, vc] {
        for peer in 1..=5 {
            n.receive(&frame(peer, 1, accept(v))).unwrap();
            n.assert_speculation_consistent();
        }
    }

    // Drive round 0 binary question to output false -> unlocks BinaryInit(0, 0),
    // BinaryFinish(0), and round 0 value coin -> round 1 unlocks ValueElect(1),
    // ValueInit(2), etc.!
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueElect {
                round: 0,
                value: vals[0],
            },
        ))
        .unwrap();
        n.assert_speculation_consistent();
        n.receive(&frame(
            peer,
            1,
            ValueCont {
                round: 0,
                values: vals.clone(),
            },
        ))
        .unwrap();
        n.assert_speculation_consistent();
        n.receive(&frame(
            peer,
            1,
            BinaryMessage::Init {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        n.assert_speculation_consistent();
        n.receive(&frame(
            peer,
            1,
            BinaryMessage::Aux {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        n.assert_speculation_consistent();
        n.receive(&frame(
            peer,
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Zero,
            }
            .into_body(0),
        ))
        .unwrap();
        n.assert_speculation_consistent();
    }
    // Also test Point 2: binary frames for a LATER value round (cob10_round = 1 while
    // current == 0) MUST file under ValueRound(1) and wake when current reaches 1,
    // matching a fresh restart from snapshot. Deliver INIT, AUX, and CONF BEFORE
    // closing question 1 so BinaryRun::would_ignore does not drop them; assert each
    // family actually enters storage and increases speculative_bytes!
    let mut prev_p1 = n.speculative_bytes(six().ids[1]);
    for body in [
        BinaryMessage::Init {
            round: 0,
            bit: false,
        }
        .into_body(1),
        BinaryMessage::Aux {
            round: 0,
            bit: false,
        }
        .into_body(1),
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::Zero,
        }
        .into_body(1),
    ] {
        n.receive(&frame(1, 1, body)).unwrap();
        let now_p1 = n.speculative_bytes(six().ids[1]);
        assert!(
            now_p1 > prev_p1,
            "future-round binary frame must enter storage and be charged while cob10_round > current"
        );
        prev_p1 = now_p1;
    }
    n.receive(&frame(
        2,
        1,
        BinaryMessage::Init {
            round: 0,
            bit: false,
        }
        .into_body(1),
    ))
    .unwrap();
    // Now send 5 BinaryFinish(1, true) AFTER INIT/AUX/CONF were stored so q(1).output
    // becomes Some(true) while current == 0 (still charged because 1 > current).
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            BinaryMessage::Finish { bit: true }.into_body(1),
        ))
        .unwrap();
    }
    assert!(n.speculative_bytes(six().ids[1]) > prev_p1);
    n.assert_speculation_consistent();

    // Deliver binary coin = true (conflicts with Zero -> moves binary to round 1!),
    // waking BinaryAux(0, 1), BinaryConf(0, 1), BinaryInit(0, 2)!
    n.deliver_binary_coin(1, 0, 0, true).unwrap();
    n.assert_speculation_consistent();

    // Finish binary round 0 with false via FINISH votes, then deliver value coin
    // to enter value round 1 (waking ValueElect(1, va), ValueInit(2, va), AND the
    // future-round binary frames for cob10_round = 1: BinaryFinish(1) has weak support
    // and uncharges immediately, matching a fresh from_stored_state restart!).
    for peer in 1..=5 {
        n.receive(&frame(peer, 1, finish(false))).unwrap();
        n.assert_speculation_consistent();
    }
    let peer1_before_r1 = n.speculative_bytes(six().ids[1]);
    n.deliver_value_coin(1, 0, [0; 48]).unwrap();
    n.assert_speculation_consistent();
    // Entering value round 1 (strong ValueInit(1, va)) moves current 0 -> 1, waking
    // ValueElect(1, va), ValueInit(2, va), AND the future-round BinaryFinish(1, true)
    // frames filed under WaitKey::ValueRound(1)!
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueInit {
                round: 1,
                value: va,
            },
        ))
        .unwrap();
        n.assert_speculation_consistent();
    }
    assert!(
        n.speculative_bytes(six().ids[1]) < peer1_before_r1,
        "entering value round 1 must wake and uncharge supported BinaryFinish(1)"
    );
    n.assert_speculation_consistent();
    let restarted = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &six().public,
        &n.stored_state(),
        &|_| true,
        STEP * 100,
    )
    .unwrap()
    .0;
    for peer in 1..=5 {
        assert_eq!(
            n.speculative_bytes(six().ids[peer]),
            restarted.speculative_bytes(six().ids[peer]),
            "running engine and restarted engine must agree on speculative bytes for peer {peer}"
        );
    }

    // Also test ratification (`advanced == true`) with buffered slot-2 speculative votes!
    let slot2_echo = frame(
        3,
        2,
        Echo {
            proposer: six().ids[3],
            amendment_digest: invented(42),
        },
    );
    n.receive(&slot2_echo).unwrap();
    n.assert_speculation_consistent();
    // Ratify slot 1 in round 1 via strong ValueFinish + BinaryFinish(true).
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueFinish {
                round: 1,
                value: va,
            },
        ))
        .unwrap();
        n.assert_speculation_consistent();
        n.receive(&frame(
            peer,
            1,
            BinaryMessage::Finish { bit: true }.into_body(1),
        ))
        .unwrap();
        n.assert_speculation_consistent();
    }
    assert_eq!(n.lowest_unratified_slot(), 2);
    n.assert_speculation_consistent();
    let peer3_before = n.speculative_bytes(six().ids[3]);
    // Now give weak support to the buffered slot-2 ECHO -> wakes via rebuilt waiting!
    n.receive(&frame(
        4,
        2,
        Echo {
            proposer: six().ids[3],
            amendment_digest: invented(42),
        },
    ))
    .unwrap();
    assert_eq!(
        n.speculative_bytes(six().ids[3]),
        peer3_before - (slot2_echo.len() - 4)
    );
    n.assert_speculation_consistent();
    // Ensure unrelated digests remain distinct and clean.
    assert_ne!(bd, cd);
}

#[test]
fn far_round_jump_collect_wakes_uses_range_query_and_wakes_distant_waiters() {
    let mut n = node(0, uniform(0));
    n.advance_time(STEP * 20);
    let a = fee(1, START, 1);
    let va = val(&a, STEP);
    for peer in 1..=5 {
        n.receive(&frame(peer, 1, accept(va))).unwrap();
    }
    // Park future-round ValueElect, BinaryInit, BinaryAux, BinaryConf, and BinaryFinish
    // at a very large round (1 billion). Deliver INIT/AUX/CONF BEFORE FINISH so none
    // are dropped by would_ignore, and assert each increases peer 1's speculative bytes!
    let far_round: u32 = 1_000_000_000;
    let mut prev = 0usize;
    for body in [
        ValueElect {
            round: far_round,
            value: va,
        },
        BinaryMessage::Init {
            round: 0,
            bit: true,
        }
        .into_body(far_round),
        BinaryMessage::Aux {
            round: 0,
            bit: true,
        }
        .into_body(far_round),
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::One,
        }
        .into_body(far_round),
    ] {
        n.receive(&frame(1, 1, body)).unwrap();
        let now = n.speculative_bytes(six().ids[1]);
        assert!(now > prev);
        prev = now;
    }
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            BinaryMessage::Finish { bit: true }.into_body(far_round),
        ))
        .unwrap();
    }
    assert!(n.speculative_bytes(six().ids[1]) > prev);
    n.assert_speculation_consistent();

    // A strong quorum of ValueInit(far_round, va) jumps `current` from 0 to 1_000_000_000
    // in one step. Range query must complete immediately, wake ValueRound(far_round),
    // uncharge ValueElect and BinaryFinish, and match a fresh restart from snapshot!
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueInit {
                round: far_round,
                value: va,
            },
        ))
        .unwrap();
    }
    assert!(n.speculative_bytes(six().ids[1]) < prev);
    n.assert_speculation_consistent();
    let restarted = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &six().public,
        &n.stored_state(),
        &|_| true,
        STEP * 20,
    )
    .unwrap()
    .0;
    assert_eq!(
        n.speculative_bytes(six().ids[1]),
        restarted.speculative_bytes(six().ids[1])
    );
}

#[test]
fn future_round_binary_init_aux_conf_wake_when_question_started_by_strong_finish() {
    // Regression test for PR #950 review point 3:
    // Start question 1 with a strong FINISH(1, va) while `current` is still 0, so
    // `question(1)` already exists before BinaryInit/Aux/Conf for cob10_round = 1 arrive.
    // Without the `cob10_round > current_round(open)` check on BinaryInit/Aux/Conf,
    // wait_key_for_frame would park them on BinaryRound(1, 0) instead of ValueRound(1)
    // and they would stay charged when `current` advances 0 -> 1.
    let mut n = node(0, uniform(0));
    n.advance_time(STEP * 50);
    let a = fee(1, START, 1);
    let va = val(&a, STEP);
    for peer in 1..=5 {
        n.receive(&frame(peer, 1, accept(va))).unwrap();
    }
    // Strong FINISH(1, va) while current == 0 starts question 1 immediately.
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueFinish {
                round: 1,
                value: va,
            },
        ))
        .unwrap();
    }
    assert_eq!(n.value_current_round(1), 0);
    assert!(
        n.has_binary_question(1, 1),
        "strong FINISH(1, va) must start binary question 1 while current == 0"
    );
    n.assert_speculation_consistent();

    // Deliver 5 BinaryInit(1, 0, true), 5 BinaryAux(1, 0, true), and 5 BinaryConf(1, 0, One)
    // while current == 0 (all charged because cob10_round = 1 > current = 0).
    let mut p1_three_bytes = 0usize;
    let mut prev_p1 = n.speculative_bytes(six().ids[1]);
    for body in [
        BinaryMessage::Init {
            round: 0,
            bit: true,
        }
        .into_body(1),
        BinaryMessage::Aux {
            round: 0,
            bit: true,
        }
        .into_body(1),
        BinaryMessage::Conf {
            round: 0,
            set: BitSet::One,
        }
        .into_body(1),
    ] {
        let f1 = frame(1, 1, body.clone());
        let f1_bytes = f1.len() - 4;
        n.receive(&f1).unwrap();
        let now_p1 = n.speculative_bytes(six().ids[1]);
        assert_eq!(
            now_p1,
            prev_p1 + f1_bytes,
            "future-round binary frame must be stored and charged while cob10_round > current"
        );
        prev_p1 = now_p1;
        p1_three_bytes += f1_bytes;
        for peer in 2..=5 {
            n.receive(&frame(peer, 1, body.clone())).unwrap();
        }
    }
    n.assert_speculation_consistent();

    // Advance current from 0 -> 1 via strong ValueInit(1, va) WITHOUT advancing question(1)'s
    // binary round. All three families (BinaryInit, BinaryAux, BinaryConf for round 1) MUST
    // wake via WaitKey::ValueRound(1) and uncharge, matching a fresh restart from snapshot!
    let p1_before_enter = n.speculative_bytes(six().ids[1]);
    for peer in 1..=5 {
        n.receive(&frame(
            peer,
            1,
            ValueInit {
                round: 1,
                value: va,
            },
        ))
        .unwrap();
    }
    let p1_after_enter = n.speculative_bytes(six().ids[1]);
    let p1_dropped = p1_before_enter
        .checked_sub(p1_after_enter)
        .expect("entering value round 1 must not increase peer 1's speculative bytes");
    assert!(
        p1_dropped >= p1_three_bytes,
        "entering value round 1 must wake and uncharge BinaryInit + BinaryAux + BinaryConf for round 1 (dropped {}, expected >= {})",
        p1_dropped,
        p1_three_bytes
    );
    n.assert_speculation_consistent();
    let restarted = SlotsEngine::from_stored_state_at(
        genesis(),
        &six().keys[0],
        &six().public,
        &n.stored_state(),
        &|_| true,
        STEP * 50,
    )
    .unwrap()
    .0;
    for peer in 1..=5 {
        assert_eq!(
            n.speculative_bytes(six().ids[peer]),
            restarted.speculative_bytes(six().ids[peer]),
            "running engine and restarted engine must agree on speculative bytes for peer {peer}"
        );
    }
}

#[test]
fn stage_rollback_fails_and_panics_after_every_nth_op_across_all_transitions() {
    use super::wire::ValidatorId;
    use std::cell::RefCell;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let seen_ops = RefCell::new(BTreeSet::<&'static str>::new());
    let verify_all_n_ops =
        |base: &SlotsEngine<'static>,
         label: &str,
         run_step: &dyn Fn(&mut SlotsEngine<'static>) -> Result<Vec<Outbound>, Error>| {
            // Clone engine by reconstructing from exact stored state at the same clock,
            // preserving `retry_after` so recovery's `retry_amendment_requests` does not
            // pre-advance it before the probed transition runs.
            let clone_engine = |src: &SlotsEngine<'static>| {
                let mut copy = SlotsEngine::from_stored_state_at(
                    genesis(),
                    &six().keys[0],
                    &six().public,
                    &src.stored_state(),
                    &|_| true,
                    STEP * 50,
                )
                .unwrap()
                .0;
                copy.set_retry_after_state(src.retry_after_state());
                copy.assert_speculation_consistent();
                copy
            };

            let canonical_out = |out: &[Outbound]| -> Vec<(Option<ValidatorId>, Message)> {
                out.iter()
                    .map(|o| {
                        (
                            o.recipient,
                            ParsedFrame::parse_run(&o.frame, &|_| true).unwrap().message,
                        )
                    })
                    .collect()
            };

            // 0. Compute clean reference outputs and post-step full in-memory snapshot.
            let mut reference = clone_engine(base);
            let before_ref_retry_after = reference.retry_after_state();
            let _ = reference.take_recorded_stage_ops();
            let expected_out = canonical_out(&run_step(&mut reference).unwrap());
            let step_ops = reference.take_recorded_stage_ops();
            assert!(
                !step_ops.is_empty(),
                "{label}: reference run must emit at least one StageOp"
            );
            seen_ops.borrow_mut().extend(step_ops);
            if label.contains("retry_after") {
                assert_ne!(
                    reference.retry_after_state(),
                    before_ref_retry_after,
                    "{label}: reference run must genuinely mutate state.retry_after"
                );
            }
            let expected_after_mem = reference.full_memory_snapshot().canonical();
            reference.assert_speculation_consistent();

            // 1. Measure exact total ops by stepping n = 1, 2, ... until the step no longer panics.
            let mut total_ops = 0usize;
            for n in 1..=256 {
                let mut copy = clone_engine(base);
                let before_stored = copy.stored_state();
                let before_mem = copy.full_memory_snapshot();
                copy.set_panic_after_stage_ops(Some(n));
                let res = catch_unwind(AssertUnwindSafe(|| run_step(&mut copy)));
                match res {
                    Err(_) => {
                        total_ops = n;
                        assert_eq!(
                            copy.stored_state(),
                            before_stored,
                            "{label}: panic after op {n} left stored_state mutated"
                        );
                        assert_eq!(
                            copy.full_memory_snapshot(),
                            before_mem,
                            "{label}: panic after op {n} left in-memory State/speculation mutated"
                        );
                        copy.assert_speculation_consistent();
                        // Replay cleanly after rollback and verify exact equivalence to reference.
                        copy.set_panic_after_stage_ops(None);
                        let replay_out = canonical_out(&run_step(&mut copy).unwrap());
                        assert_eq!(
                            replay_out, expected_out,
                            "{label}: clean replay after op-{n} panic differed in outputs"
                        );
                        assert_eq!(
                        copy.full_memory_snapshot().canonical(),
                        expected_after_mem,
                        "{label}: clean replay after op-{n} panic differed in full memory state"
                    );
                        copy.assert_speculation_consistent();
                    }
                    Ok(Ok(_)) => break,
                    Ok(Err(e)) => panic!("{label}: unexpected error on probe {n}: {e:?}"),
                }
            }
            assert!(
                total_ops > 0,
                "{label}: transition must perform at least one StageOp write"
            );

            // 2. Also test Err rollback after all writes complete (`fail_after_stage_ops`).
            let mut copy = clone_engine(base);
            let before_stored = copy.stored_state();
            let before_mem = copy.full_memory_snapshot();
            copy.set_fail_after_stage_ops(Some(total_ops));
            assert_eq!(run_step(&mut copy), Err(Error::InvalidSignature));
            assert_eq!(
                copy.stored_state(),
                before_stored,
                "{label}: Err rollback after {total_ops} ops left stored_state mutated"
            );
            assert_eq!(
            copy.full_memory_snapshot(),
            before_mem,
            "{label}: Err rollback after {total_ops} ops left in-memory State/speculation mutated"
        );
            copy.assert_speculation_consistent();
            copy.set_fail_after_stage_ops(None);
            let replay_out = canonical_out(&run_step(&mut copy).unwrap());
            assert_eq!(replay_out, expected_out);
            assert_eq!(copy.full_memory_snapshot().canonical(), expected_after_mem);
            copy.assert_speculation_consistent();

            // 3. Also test StageCommitGuard panic AFTER update_speculation + index_ratifications
            // have mutated speculation / ratified_prefixes!
            let mut copy = clone_engine(base);
            let before_stored = copy.stored_state();
            let before_mem = copy.full_memory_snapshot();
            copy.set_panic_after_speculation_update(true);
            assert!(
                catch_unwind(AssertUnwindSafe(|| run_step(&mut copy))).is_err(),
                "{label}: commit-phase panic must fire"
            );
            assert_eq!(
                copy.stored_state(),
                before_stored,
                "{label}: StageCommitGuard panic left stored_state mutated"
            );
            assert_eq!(
                copy.full_memory_snapshot(),
                before_mem,
                "{label}: StageCommitGuard panic left in-memory State/speculation mutated"
            );
            copy.assert_speculation_consistent();
            let replay_out = canonical_out(&run_step(&mut copy).unwrap());
            assert_eq!(replay_out, expected_out);
            assert_eq!(copy.full_memory_snapshot().canonical(), expected_after_mem);
            copy.assert_speculation_consistent();
        };

    let a = fee(1, START, 1);
    let b = fee(1, START, 2);
    let ad = a.digest().unwrap();
    let va = val(&a, STEP);
    let vb = val(&b, STEP);

    // Transition 0: Unknown-digest ECHO -> MentionerInsert + RequestedInsert!
    let mut eng = node(0, uniform(0));
    eng.advance_time(STEP * 50);
    let early_echo1 = frame(
        1,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    );
    verify_all_n_ops(&eng, "unknown-digest ECHO (MentionerInsert)", &|e| {
        e.receive(&early_echo1)
    });
    eng.receive(&early_echo1).unwrap();
    // Second ECHO gives weak support for unknown digest -> populates `requested`!
    let early_echo2 = frame(
        2,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    );
    verify_all_n_ops(&eng, "2nd unknown-digest ECHO (RequestedInsert)", &|e| {
        e.receive(&early_echo2)
    });
    eng.receive(&early_echo2).unwrap();
    assert!(eng.requested_digests().contains(&ad));

    // Transition 1: Broadcast INIT resolving missing text (TextPrev + RequestedRemove + Broadcast),
    // operator_yes -> ECHO, operator_withdraw_yes, and 5th ECHO -> READY -> pending!
    let init_a = frame(1, 1, Init(a.clone()));
    verify_all_n_ops(
        &eng,
        "broadcast INIT (TextPrev + RequestedRemove + Broadcast)",
        &|e| e.receive(&init_a),
    );
    eng.receive(&init_a).unwrap();
    assert!(!eng.requested_digests().contains(&ad));
    verify_all_n_ops(&eng, "operator_yes -> ECHO", &|e| e.operator_yes(a.clone()));
    eng.operator_yes(a.clone()).unwrap();
    verify_all_n_ops(&eng, "operator_withdraw_yes", &|e| {
        e.operator_withdraw_yes(ad).map(|_| Vec::new())
    });
    eng.receive(&frame(
        3,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    ))
    .unwrap();
    let echo4 = frame(
        4,
        1,
        Echo {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    );
    verify_all_n_ops(&eng, "ECHO quorum -> READY", &|e| e.receive(&echo4));
    eng.receive(&echo4).unwrap();
    for peer in [1, 2, 3] {
        eng.receive(&frame(
            peer,
            1,
            Ready {
                proposer: six().ids[1],
                amendment_digest: ad,
            },
        ))
        .unwrap();
    }
    let ready4 = frame(
        4,
        1,
        Ready {
            proposer: six().ids[1],
            amendment_digest: ad,
        },
    );
    verify_all_n_ops(&eng, "READY quorum -> pending", &|e| e.receive(&ready4));
    eng.receive(&ready4).unwrap();

    // Transition 2: own tick_batch (last_check_t) + peer CHECK quorum -> ACCEPT!
    verify_all_n_ops(&eng, "tick_batch (last_check_t)", &|e| {
        e.tick_batch(STEP, 1).map(|(out, _)| out)
    });
    eng.tick_batch(STEP, 1).unwrap();
    for peer in [1, 2, 3] {
        eng.receive(&frame(
            peer,
            0,
            Check {
                time: STEP,
                pairs: vec![(1, ad)],
            },
        ))
        .unwrap();
    }
    let check4 = frame(
        4,
        0,
        Check {
            time: STEP,
            pairs: vec![(1, ad)],
        },
    );
    verify_all_n_ops(&eng, "CHECK -> ACCEPT", &|e| e.receive(&check4));
    eng.receive(&check4).unwrap();

    // Transition 3: ACCEPT -> ELECT (5th ACCEPT makes va valid and triggers ValueElect!).
    for peer in [1, 2, 3] {
        eng.receive(&frame(peer, 1, accept(va))).unwrap();
    }
    let accept4 = frame(4, 1, accept(va));
    verify_all_n_ops(&eng, "ACCEPT -> ELECT", &|e| e.receive(&accept4));
    eng.receive(&accept4).unwrap();

    // Also make vb valid so CONT has 2 values and triggers binary question & value coin.
    for peer in 1..=5 {
        eng.receive(&frame(peer, 1, accept(vb))).unwrap();
    }
    let mut both = vec![va, vb];
    both.sort();
    for peer in [1, 2, 3, 4] {
        eng.receive(&frame(
            peer,
            1,
            ValueElect {
                round: 0,
                value: both[0],
            },
        ))
        .unwrap();
    }
    // Transition 4: CONT -> BinaryInit (5th peer CONT triggers binary question 0 INIT!).
    for peer in [1, 2, 3, 4] {
        eng.receive(&frame(
            peer,
            1,
            ValueCont {
                round: 0,
                values: both.clone(),
            },
        ))
        .unwrap();
    }
    let cont5 = frame(
        5,
        1,
        ValueCont {
            round: 0,
            values: both.clone(),
        },
    );
    verify_all_n_ops(&eng, "CONT -> BinaryInit", &|e| e.receive(&cont5));
    eng.receive(&cont5).unwrap();

    // Transition 5: BinaryCoin (drive binary question 0 to coin wait, then test coin rollback).
    for peer in 1..=5 {
        eng.receive(&frame(
            peer,
            1,
            BinaryMessage::Init {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        eng.receive(&frame(
            peer,
            1,
            BinaryMessage::Aux {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        eng.receive(&frame(
            peer,
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Zero,
            }
            .into_body(0),
        ))
        .unwrap();
    }
    assert_eq!(eng.awaiting_binary_coins(1), vec![(0, 0)]);
    verify_all_n_ops(&eng, "deliver_binary_coin", &|e| {
        e.deliver_binary_coin(1, 0, 0, false)
    });
    eng.deliver_binary_coin(1, 0, 0, false).unwrap();
    for peer in 1..=5 {
        eng.receive(&frame(peer, 1, finish(false))).unwrap();
    }

    // Transition 6: ValueCoin (CONT -> ValueInit(round 1) via deliver_value_coin!).
    assert_eq!(eng.awaiting_value_coins(1), vec![0]);
    verify_all_n_ops(&eng, "deliver_value_coin -> ValueInit", &|e| {
        e.deliver_value_coin(1, 0, [0x11; 48])
    });
    eng.deliver_value_coin(1, 0, [0x11; 48]).unwrap();

    // Transition 7: Ratification (ValueFinish + 4th peer BinaryFinish(true) + own = 5 -> open=2!).
    // Also exercises StageCommitGuard rollback on `projection` + `ratified_prefixes` + `speculation`!
    for peer in 1..=5 {
        eng.receive(&frame(
            peer,
            1,
            ValueFinish {
                round: 1,
                value: va,
            },
        ))
        .unwrap();
    }
    for peer in 1..=3 {
        eng.receive(&frame(
            peer,
            1,
            BinaryMessage::Finish { bit: true }.into_body(1),
        ))
        .unwrap();
    }
    assert_eq!(eng.lowest_unratified_slot(), 1);
    let final_bin_finish = frame(4, 1, BinaryMessage::Finish { bit: true }.into_body(1));
    verify_all_n_ops(&eng, "ratification advancing open + projection", &|e| {
        e.receive(&final_bin_finish)
    });
    eng.receive(&final_bin_finish).unwrap();
    assert_eq!(eng.lowest_unratified_slot(), 2);

    // Transition 8: Exercise `retry_after` mutation + rollback inside `stage()`!
    // Use a 1-member view for slot 1 (`{me}`, t=0, q=1) and a 6-member view for slot 2.
    // Ratify slot 2 WITHOUT its amendment text, drive slot 1 to `awaiting_binary_coins(1)`,
    // then run `deliver_binary_coin(1, 0, 0, true)`: slot 1 ratifies inside `deliver_coin`,
    // `open` advances 1 -> 3, and `request_missing_ratified_texts` -> `retry_texts` mutates
    // `state.retry_after` from `None` to `Some(...)` inside `stage()`!
    let solo_view = TrustView::new(
        chain(),
        six().ids[0],
        4,
        1,
        vec![subset(&[six().ids[0]], 0, 1)],
    )
    .unwrap();
    let next_view =
        TrustView::new(chain(), six().ids[0], 5, 2, vec![subset(&six().ids, 1, 5)]).unwrap();
    let mut eng_retry = node(0, solo_view);
    eng_retry.advance_time(STEP * 50);
    eng_retry.install_view(next_view).unwrap();
    // Ratify slot 2 without its amendment text (under the 6-member view).
    let c = fee(2, START, 3);
    let vc = val(&c, STEP * 2);
    for peer in 1..=5 {
        eng_retry.receive(&frame(peer, 2, accept(vc))).unwrap();
        eng_retry
            .receive(&frame(
                peer,
                2,
                ValueFinish {
                    round: 0,
                    value: vc,
                },
            ))
            .unwrap();
        eng_retry
            .receive(&frame(
                peer,
                2,
                BinaryMessage::Finish { bit: true }.into_body(0),
            ))
            .unwrap();
    }
    // Drive slot 1 (under solo view) to awaiting binary coin (0, 0).
    eng_retry.propose(a.clone()).unwrap();
    eng_retry.operator_yes(a.clone()).unwrap();
    eng_retry.tick_batch(STEP, 1).unwrap();
    assert_eq!(eng_retry.awaiting_binary_coins(1), vec![(0, 0)]);
    assert_eq!(eng_retry.lowest_unratified_slot(), 1);
    assert_eq!(eng_retry.retry_after_state(), None);
    verify_all_n_ops(
        &eng_retry,
        "deliver_binary_coin ratification with missing text (retry_after)",
        &|e| e.deliver_binary_coin(1, 0, 0, true),
    );
    eng_retry.deliver_binary_coin(1, 0, 0, true).unwrap();
    assert_eq!(eng_retry.lowest_unratified_slot(), 3);
    assert!(
        eng_retry.retry_after_state().is_some(),
        "ratifying a missing amendment text via deliver_binary_coin must mutate state.retry_after"
    );

    // Prove every non-coin StageOp variant was genuinely exercised and rolled back.
    let seen = seen_ops.into_inner();
    for expected_op in [
        "CheckInsert",
        "TextPrev",
        "YesPrev",
        "RequestedInsert",
        "RequestedRemove",
        "MentionerInsert",
        "PendingInsert",
        "PendingRemove",
        "RatifiedInsert",
        "SlotCreated",
        "SlotAcceptInsert",
        "SlotValidInsert",
        "SlotSupportedInsert",
        "SlotHasValidValue",
        "Broadcast",
        "Value",
    ] {
        assert!(
            seen.contains(expected_op),
            "expected StageOp::{expected_op} to be exercised in rollback test, saw: {seen:?}"
        );
    }
}

#[test]
fn stage_rollback_covers_coin_book_coin_mail_and_rebuild_commit_guard() {
    use super::coin::{CoinKeySpec, CoinSubsetSpec, LocalCoinSecrets};
    use super::wire::{check_cobalt_coin_key, ValidatorId};
    use postfiat_crypto_provider::cobalt_coin::CoinSecretShare;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let scalar = |n: u8| {
        let mut bytes = [0u8; 32];
        bytes[31] = n;
        CoinSecretShare::from_bytes(&bytes).unwrap()
    };
    let point =
        |n: u8| CoinKey::new(scalar(n).public_key().unwrap(), &check_cobalt_coin_key).unwrap();
    let common_subset = subset(&six().ids, 1, 5);
    let make_spec = |n: u8, dealer_idx: usize| CoinKeySpec {
        dealer: six().ids[dealer_idx],
        public_key: point(n),
        subsets: BTreeMap::from([(
            common_subset.digest(&chain()),
            CoinSubsetSpec {
                subset: common_subset.clone(),
                commitment: vec![point(n), point(3)],
            },
        )]),
    };
    let place_of = |idx: usize| -> u16 {
        (common_subset
            .members()
            .iter()
            .position(|id| *id == six().ids[idx])
            .unwrap()
            + 1) as u16
    };
    let holder_share = |n: u8, place: u16| {
        let val = u16::from(n) + place * 3;
        let mut bytes = [0u8; 32];
        bytes[30..32].copy_from_slice(&val.to_be_bytes());
        CoinSecretShare::from_bytes(&bytes).unwrap()
    };
    let specs = vec![make_spec(11, 0), make_spec(17, 1)];
    let own_place = place_of(0);
    let make_secrets = || {
        let mut local_secrets = LocalCoinSecrets::default();
        for (n, spec) in [(11u8, &specs[0]), (17u8, &specs[1])] {
            local_secrets.holder_shares.insert(
                (
                    spec.public_key.clone(),
                    common_subset.digest(&chain()),
                    own_place,
                ),
                holder_share(n, own_place),
            );
        }
        local_secrets
    };
    let coin_genesis = GenesisConfig {
        start_digest: START,
        first_time: STEP,
        find_delay_ms: 0,
        rule_switch_delay_ms: 0,
        initial_validators: (0..6)
            .map(|i| {
                (
                    six().ids[i],
                    super::wire::ValidatorKeys::new(six().public[i], [i as u8 + 1; 64]),
                )
            })
            .collect(),
        initial_coin_keys: specs
            .iter()
            .map(|s| (s.dealer, s.public_key.clone()))
            .collect(),
        initial_coin_subsets: specs
            .iter()
            .map(|s| {
                (
                    s.public_key.clone(),
                    s.subsets.values().map(|sub| sub.subset.clone()).collect(),
                )
            })
            .collect(),
        catalog: RuleCatalog::default(),
    };

    // 1. Test `CoinBookAttached` rollback (panic + Err + commit-phase panic + clean replay)!
    let mut base = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        coin_genesis.clone(),
        &check_cobalt_coin_key,
    )
    .unwrap();
    base.advance_time(STEP * 50);
    let before_attach_stored = base.stored_state();
    let before_mem = base.full_memory_snapshot();
    let mut ref_attach = SlotsEngine::from_stored_state_at(
        coin_genesis.clone(),
        &six().keys[0],
        &six().public,
        &before_attach_stored,
        &check_cobalt_coin_key,
        STEP * 50,
    )
    .unwrap()
    .0;
    assert_eq!(ref_attach.full_memory_snapshot(), before_mem);
    let _ = ref_attach.take_recorded_stage_ops();
    let expected_attach_out = ref_attach
        .attach_coin_book(specs.clone(), make_secrets())
        .unwrap();
    assert!(ref_attach
        .take_recorded_stage_ops()
        .contains(&"CoinBookAttached"));
    let expected_attach_mem = ref_attach.full_memory_snapshot();

    base.set_panic_after_stage_ops(Some(1));
    assert!(catch_unwind(AssertUnwindSafe(|| {
        base.attach_coin_book(specs.clone(), make_secrets())
    }))
    .is_err());
    assert_eq!(base.full_memory_snapshot(), before_mem);
    base.set_panic_after_stage_ops(None);
    base.set_fail_after_stage_ops(Some(1));
    assert_eq!(
        base.attach_coin_book(specs.clone(), make_secrets()),
        Err(Error::InvalidSignature)
    );
    assert_eq!(base.full_memory_snapshot(), before_mem);
    base.set_fail_after_stage_ops(None);
    base.set_panic_after_speculation_update(true);
    assert!(catch_unwind(AssertUnwindSafe(|| {
        base.attach_coin_book(specs.clone(), make_secrets())
    }))
    .is_err());
    assert_eq!(base.full_memory_snapshot(), before_mem);
    base.assert_speculation_consistent();
    let attach_out = base
        .attach_coin_book(specs.clone(), make_secrets())
        .unwrap();
    assert_eq!(attach_out, expected_attach_out);
    assert_eq!(base.full_memory_snapshot(), expected_attach_mem);

    // 2. Test `CoinMailGroup` rollback (panic + Err + commit-phase panic + clean replay)!
    // Drive slot 1 to `awaiting_binary_coins(1) == [(0, 0)]` so `tag1` is supported
    // (`coin_support == true`), ensuring `receive_coin` takes the `self.stage(...)`
    // path and records `StageOp::CoinMailGroup`.
    let a1 = fee(1, START, 1);
    let a2 = fee(1, START, 2);
    let v1 = val(&a1, STEP);
    let v2 = val(&a2, STEP);
    base.receive(&frame(1, 1, Init(a1.clone()))).unwrap();
    base.receive(&frame(2, 1, Init(a2.clone()))).unwrap();
    for peer in 1..=5 {
        base.receive(&frame(peer, 1, accept(v1))).unwrap();
        base.receive(&frame(peer, 1, accept(v2))).unwrap();
    }
    let mut both = vec![v1, v2];
    both.sort();
    for peer in 1..=4 {
        base.receive(&frame(
            peer,
            1,
            ValueElect {
                round: 0,
                value: both[0],
            },
        ))
        .unwrap();
    }
    for peer in 1..=5 {
        base.receive(&frame(
            peer,
            1,
            ValueCont {
                round: 0,
                values: both.clone(),
            },
        ))
        .unwrap();
    }
    for peer in 1..=5 {
        base.receive(&frame(
            peer,
            1,
            BinaryMessage::Init {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        base.receive(&frame(
            peer,
            1,
            BinaryMessage::Aux {
                round: 0,
                bit: false,
            }
            .into_body(0),
        ))
        .unwrap();
        base.receive(&frame(
            peer,
            1,
            BinaryMessage::Conf {
                round: 0,
                set: BitSet::Zero,
            }
            .into_body(0),
        ))
        .unwrap();
    }
    assert_eq!(base.awaiting_binary_coins(1), vec![(0, 0)]);

    let tag1 = Digest::coin_tag(&chain(), 1, 0, Some(0));
    let peer1_place = place_of(1);
    let share_body = MessageBody::Share {
        tag: tag1,
        public_key: point(11),
        subset_digest: common_subset.digest(&chain()),
        place: peer1_place,
        share: holder_share(11, peer1_place).sign_tag(&tag1.0).unwrap(),
    };
    let share_frame = frame(1, 1, share_body);
    let before_share_stored = base.stored_state();
    let clone_with_coins = || {
        let mut copy = SlotsEngine::from_stored_state_at(
            coin_genesis.clone(),
            &six().keys[0],
            &six().public,
            &before_share_stored,
            &check_cobalt_coin_key,
            STEP * 50,
        )
        .unwrap()
        .0;
        copy.attach_coin_book(specs.clone(), make_secrets())
            .unwrap();
        copy
    };
    let mut base = clone_with_coins();
    let before_share = base.full_memory_snapshot();
    let canonical_out = |out: &[Outbound]| -> Vec<(Option<ValidatorId>, Message)> {
        out.iter()
            .map(|o| {
                (
                    o.recipient,
                    ParsedFrame::parse_run(&o.frame, &check_cobalt_coin_key)
                        .unwrap()
                        .message,
                )
            })
            .collect()
    };
    let mut ref_share = clone_with_coins();
    assert_eq!(ref_share.full_memory_snapshot(), before_share);
    let _ = ref_share.take_recorded_stage_ops();
    let expected_share_out = canonical_out(&ref_share.receive(&share_frame).unwrap());
    assert!(ref_share
        .take_recorded_stage_ops()
        .contains(&"CoinMailGroup"));
    let expected_share_mem = ref_share.full_memory_snapshot().canonical();
    let mut share_ops = 0usize;
    for op_n in 1..=16 {
        let mut copy = clone_with_coins();
        copy.set_panic_after_stage_ops(Some(op_n));
        match catch_unwind(AssertUnwindSafe(|| copy.receive(&share_frame))) {
            Err(_) => {
                share_ops = op_n;
                assert_eq!(copy.full_memory_snapshot(), before_share);
                copy.assert_speculation_consistent();
                copy.set_panic_after_stage_ops(None);
                let replay_out = canonical_out(&copy.receive(&share_frame).unwrap());
                assert_eq!(replay_out, expected_share_out);
                assert_eq!(copy.full_memory_snapshot().canonical(), expected_share_mem);
                copy.assert_speculation_consistent();
            }
            Ok(Ok(_)) => break,
            Ok(Err(e)) => panic!("unexpected error on CoinMailGroup probe {op_n}: {e:?}"),
        }
    }
    assert!(
        share_ops > 0,
        "CoinMailGroup share delivery must perform at least one StageOp"
    );
    base.set_fail_after_stage_ops(Some(share_ops));
    assert_eq!(base.receive(&share_frame), Err(Error::InvalidSignature));
    assert_eq!(base.full_memory_snapshot(), before_share);
    base.set_fail_after_stage_ops(None);
    base.set_panic_after_speculation_update(true);
    assert!(catch_unwind(AssertUnwindSafe(|| base.receive(&share_frame))).is_err());
    assert_eq!(base.full_memory_snapshot(), before_share);
    base.assert_speculation_consistent();
    let out = canonical_out(&base.receive(&share_frame).unwrap());
    assert_eq!(out, expected_share_out);
    assert_eq!(base.full_memory_snapshot().canonical(), expected_share_mem);

    // 3. Test `StageCommitGuard` on an `Err` from `rebuild_from_snapshot`!
    // Put live future-slot coin mail for `point(11)` at slot 2, then ratify a
    // `RemoveCoinKey` for `point(11)` at slot 1. That removes the buffered slot-2
    // coin mail (`removed = true`), taking the `if let Some(snapshot)` rebuild branch
    // in `stage()`. Injecting `fail_rebuild_from_snapshot` MUST roll back the entire
    // ratification (including `projection`, `ratified_prefixes`, `speculation`, and
    // `coin_mail`), and re-running cleanly MUST commit and drop the removed key's mail!
    let mut base2 = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        coin_genesis.clone(),
        &check_cobalt_coin_key,
    )
    .unwrap();
    base2.advance_time(STEP * 50);
    base2
        .attach_coin_book(specs.clone(), make_secrets())
        .unwrap();
    let tag2 = Digest::coin_tag(&chain(), 2, 0, Some(0));
    let future_coin = frame(
        1,
        2,
        MessageBody::Coin {
            tag: tag2,
            public_key: point(11),
            signature: scalar(11).sign_tag(&tag2.0).unwrap(),
        },
    );
    base2.receive(&future_coin).unwrap();
    assert!(base2.stored_messages().contains(&future_coin));

    let remove_key = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::RemoveCoinKey {
            dealer: six().ids[0],
            key: point(11),
        },
    };
    let v_rem = val(&remove_key, STEP);
    base2
        .receive(&frame(1, 1, Init(remove_key.clone())))
        .unwrap();
    for peer in 1..=5 {
        base2.receive(&frame(peer, 1, accept(v_rem))).unwrap();
        base2
            .receive(&frame(
                peer,
                1,
                ValueFinish {
                    round: 0,
                    value: v_rem,
                },
            ))
            .unwrap();
    }
    for peer in 1..=3 {
        base2
            .receive(&frame(
                peer,
                1,
                BinaryMessage::Finish { bit: true }.into_body(0),
            ))
            .unwrap();
    }
    let trigger_rebuild = frame(4, 1, BinaryMessage::Finish { bit: true }.into_body(0));
    let before_rebuild_stored = base2.stored_state();
    let mut ref_rebuild = SlotsEngine::from_stored_state_at(
        coin_genesis.clone(),
        &six().keys[0],
        &six().public,
        &before_rebuild_stored,
        &check_cobalt_coin_key,
        STEP * 50,
    )
    .unwrap()
    .0;
    ref_rebuild
        .attach_coin_book(specs.clone(), make_secrets())
        .unwrap();
    let mut base2 = SlotsEngine::from_stored_state_at(
        coin_genesis.clone(),
        &six().keys[0],
        &six().public,
        &before_rebuild_stored,
        &check_cobalt_coin_key,
        STEP * 50,
    )
    .unwrap()
    .0;
    base2
        .attach_coin_book(specs.clone(), make_secrets())
        .unwrap();
    let before_rebuild = base2.full_memory_snapshot();
    assert_eq!(ref_rebuild.full_memory_snapshot(), before_rebuild);
    let expected_rebuild_out = canonical_out(&ref_rebuild.receive(&trigger_rebuild).unwrap());
    let expected_rebuild_mem = ref_rebuild.full_memory_snapshot().canonical();

    base2.set_fail_rebuild_from_snapshot(true);
    assert_eq!(
        base2.receive(&trigger_rebuild),
        Err(Error::InvalidSignature),
        "rebuild_from_snapshot error path must be hit when removing a coin key with live mail"
    );
    assert_eq!(
        base2.full_memory_snapshot(),
        before_rebuild,
        "StageCommitGuard must roll back full in-memory state when rebuild_from_snapshot errors"
    );
    assert!(base2.stored_messages().contains(&future_coin));
    base2.assert_speculation_consistent();
    // Clean replay after rebuild failure matches clean reference outputs & full memory state!
    let rebuild_out = canonical_out(&base2.receive(&trigger_rebuild).unwrap());
    assert_eq!(rebuild_out, expected_rebuild_out);
    assert_eq!(
        base2.full_memory_snapshot().canonical(),
        expected_rebuild_mem
    );
    assert_eq!(base2.lowest_unratified_slot(), 2);
    assert!(!base2.stored_messages().contains(&future_coin));
    base2.assert_speculation_consistent();
}

#[test]
fn built_in_rule_catalog_enforces_pq_quota_bounds_steps_coupling_and_refuses_unknown_names() {
    use postfiat_types::pq_proof_quota::PqBlockQuota;

    let built_in = RuleCatalog::built_in();
    assert!(built_in.switches.is_empty());
    assert_eq!(built_in.settings.len(), 2);
    assert_eq!(
        built_in.settings[PQ_MAX_PROOFS_SETTING],
        SettingRule {
            initial: 4,
            min: 1,
            max: 16,
            required_switch: None,
            widened: None,
        }
    );
    assert_eq!(
        built_in.settings[PQ_MAX_VERIFY_UNITS_SETTING],
        SettingRule {
            initial: 1_024,
            min: 256,
            max: 4_096,
            required_switch: None,
            widened: None,
        }
    );

    // Carryover constructor validates bounds and U_cap >= 255 * P coupling.
    for (p, u) in [(1, 256), (4, 1_020), (8, 2_040), (16, 4_080), (16, 4_096)] {
        let cat = RuleCatalog::built_in_with_pq_quota(p, u).unwrap();
        assert_eq!(cat.initial_settings()[PQ_MAX_PROOFS_SETTING], p);
        assert_eq!(cat.initial_settings()[PQ_MAX_VERIFY_UNITS_SETTING], u);
        assert_eq!(
            RuleCatalog::built_in_from_pq_quota(PqBlockQuota::new(p, u).unwrap()).unwrap(),
            cat
        );
    }
    for (p, u) in [
        (0, 1_024),
        (17, 4_096),
        (1, 255),
        (1, 4_097),
        (4, 1_019),
        (8, 2_039),
        (16, 4_079),
    ] {
        assert_eq!(
            RuleCatalog::built_in_with_pq_quota(p, u),
            Err(Error::InvalidGenesis)
        );
    }

    // RuleCatalog::validate (via SlotsEngine::new) rejects half-configured or out-of-spec catalogs.
    let make_genesis = |catalog: RuleCatalog| GenesisConfig {
        catalog,
        ..genesis()
    };
    let mut only_proofs = built_in.clone();
    only_proofs.settings.remove(PQ_MAX_VERIFY_UNITS_SETTING);
    assert!(matches!(
        SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            make_genesis(only_proofs),
            &|_| true,
        ),
        Err(Error::InvalidGenesis)
    ));
    let mut only_units = built_in.clone();
    only_units.settings.remove(PQ_MAX_PROOFS_SETTING);
    assert!(matches!(
        SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            make_genesis(only_units),
            &|_| true,
        ),
        Err(Error::InvalidGenesis)
    ));
    let mut bad_max = built_in.clone();
    bad_max.settings.get_mut(PQ_MAX_PROOFS_SETTING).unwrap().max = 17;
    assert!(matches!(
        SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            make_genesis(bad_max),
            &|_| true,
        ),
        Err(Error::InvalidGenesis)
    ));
    let mut bad_initial_coupling = built_in.clone();
    bad_initial_coupling
        .settings
        .get_mut(PQ_MAX_VERIFY_UNITS_SETTING)
        .unwrap()
        .initial = 1_000;
    assert!(matches!(
        SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            make_genesis(bad_initial_coupling),
            &|_| true,
        ),
        Err(Error::InvalidGenesis)
    ));
    // Out-of-range `widened` bounds on either PQ quota setting are also rejected.
    for (target, lo, hi) in [
        (PQ_MAX_PROOFS_SETTING, 0u64, 16u64),
        (PQ_MAX_PROOFS_SETTING, 1, 17),
        (PQ_MAX_VERIFY_UNITS_SETTING, 255, 4_096),
        (PQ_MAX_VERIFY_UNITS_SETTING, 256, 4_097),
    ] {
        let mut bad_widened = built_in.clone();
        bad_widened.switches.insert("widen".into(), false);
        bad_widened.settings.get_mut(target).unwrap().widened = Some(("widen".into(), lo, hi));
        assert!(
            matches!(
                SlotsEngine::new(
                    uniform(0),
                    &six().keys[0],
                    &six().public,
                    make_genesis(bad_widened),
                    &|_| true,
                ),
                Err(Error::InvalidGenesis)
            ),
            "out-of-range widened ({lo}, {hi}) on {target} must fail validation"
        );
    }

    // Build a 6-node network using the COB-11 built-in catalog.
    let g = make_genesis(built_in.clone());
    let mut net = Network::new();
    net.nodes = (0..6)
        .map(|i| {
            SlotsEngine::new(
                uniform(i),
                &six().keys[i],
                &six().public,
                g.clone(),
                &|_| true,
            )
            .unwrap()
        })
        .collect();
    let mut prev = START;
    let mut slot = 1u64;
    let mut time = STEP;

    // Helper: assert an amendment is refused by COB-11 / COB-13 even if a peer sends INIT
    // and the local operator explicitly calls `operator_yes`: zero ECHO frames are emitted.
    let assert_refused = |net: &mut Network, slot: u64, prev: Digest, body: AmendmentBody| {
        assert!(
            !net.nodes[1].slot_state().is_eligible(&built_in, &body),
            "expected ineligible body: {body:?}"
        );
        let a = change(slot, prev, body);
        let d = a.digest().unwrap();
        let init_out = net.nodes[1]
            .receive(&frame(LIAR, slot, Init(a.clone())))
            .unwrap();
        assert!(
            init_out.is_empty(),
            "peer INIT for ineligible amendment must not emit ECHO: {a:?}"
        );
        let yes_out = net.nodes[1].operator_yes(a).unwrap();
        assert!(
            yes_out.is_empty(),
            "COB-13 must refuse support (no ECHO) even after operator_yes"
        );
        net.nodes[1].operator_withdraw_yes(d).unwrap();
    };

    // Helper: propose, approve on all 6 nodes, and ratify an eligible amendment through the network.
    let ratify = |net: &mut Network,
                  slot: &mut u64,
                  prev: &mut Digest,
                  time: &mut u64,
                  body: AmendmentBody| {
        let a = change(*slot, *prev, body);
        let expected_d = a.digest().unwrap();
        net.propose(0, &a);
        net.drain();
        for i in 0..6 {
            net.tick(i, *time);
        }
        net.settle(*slot, false, false);
        assert_eq!(net.nodes[0].slot_state().applied_through, *slot);
        assert_eq!(net.nodes[0].slot_state().previous, expected_d);
        *prev = expected_d;
        *slot += 1;
        *time += STEP;
    };

    // 1. Every other setting and switch name (including all 14 FastPay names and height gates)
    //    MUST be refused as unknown.
    for unknown_setting in [
        "storage_price",
        "V",
        "load_limit",
        "max_bytes",
        "max_work",
        "order_min_fee",
        "fee_bytes_per_unit",
        "order_ml_dsa_87_fee",
        "order_slh_dsa_fee",
        "deposit_min_fee",
        "deposit_new_coin_fee",
        "deposit_ml_dsa_87_fee",
        "deposit_slh_dsa_fee",
        "accepted_signature_kinds",
        "pq_quota_v1_activation_height",
        "pq_congestion_pricing_v1_activation_height",
        "fee",
        "capacity",
    ] {
        assert_refused(
            &mut net,
            slot,
            prev,
            AmendmentBody::Setting {
                name: unknown_setting.into(),
                value: 1,
            },
        );
    }
    for unknown_switch in [
        "upgrade",
        "fastpay_v2",
        "pq_quota_v1",
        "V",
        "load_limit",
        "max_bytes",
        "storage_price",
        "pq_quota_v1_activation_height",
        "pq_congestion_pricing_v1_activation_height",
    ] {
        assert_refused(
            &mut net,
            slot,
            prev,
            AmendmentBody::RuleSwitch {
                name: unknown_switch.into(),
                enabled: true,
            },
        );
    }

    // 2. No-ops and out-of-range values at launch (P = 4, U_cap = 1_024).
    for (name, bad_val) in [
        (PQ_MAX_PROOFS_SETTING, 0),
        (PQ_MAX_PROOFS_SETTING, 4),
        (PQ_MAX_PROOFS_SETTING, 17),
        (PQ_MAX_VERIFY_UNITS_SETTING, 255),
        (PQ_MAX_VERIFY_UNITS_SETTING, 1_024),
        (PQ_MAX_VERIFY_UNITS_SETTING, 4_097),
    ] {
        assert_refused(
            &mut net,
            slot,
            prev,
            AmendmentBody::Setting {
                name: name.into(),
                value: bad_val,
            },
        );
    }

    // 3. Coupling refuses raising P -> 8 while U_cap = 1_024 < 2_040,
    //    and refuses lowering U_cap -> 1_019 < 255 * 4 = 1_020.
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 1_019,
        },
    );
    assert!(net.nodes[0].slot_state().is_eligible(
        &built_in,
        &AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 1_020,
        },
    ));

    let finalize_through = |net: &mut Network, through: u64| {
        let listed: Vec<_> = (1..=through)
            .map(|k| (k, net.nodes[0].ratified()[&k]))
            .collect();
        let final_z = listed.last().unwrap().1.time;
        for n in &mut net.nodes {
            n.mark_block_final(final_z, listed.iter().copied()).unwrap();
        }
    };

    // Slot 1: raise U_cap to 2_039 (still 1 unit short of 255 * 8 = 2_040).
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_039,
        },
    );
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );
    // B.3.4: a second open U_cap change is refused while slot 1 is still open.
    let second_open_u = change(
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
    );
    assert!(!net.nodes[1].eligible(&second_open_u));
    finalize_through(&mut net, slot - 1);

    // Slot 2: raise U_cap to 2_040; step rule still refuses 4 -> 5/6/7/9/16, permits 4 -> 8.
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
    );
    for disallowed_p in [5, 6, 7, 9, 16] {
        assert_refused(
            &mut net,
            slot,
            prev,
            AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: disallowed_p,
            },
        );
    }

    // Slot 3: raise P: 4 -> 8 while U_cap = 2_040 is still open (one open change of each
    // setting is allowed simultaneously and checked on the combined pair (8, 2_040)).
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );
    // At (8, 2_040) with both open: another U_cap or P change is refused.
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_039,
        },
    );
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );
    // Finalize slot 2 (U_cap = 2_040) while leaving slot 3 (P = 8) still open, then raise U_cap
    // to 4_080 in Slot 4: P = 16 stays refused until P = 8 is in force via mark_block_final!
    finalize_through(&mut net, 2);

    // Slot 4: raise U_cap to 4_080; step rule refuses 8 -> 9/12/15, and ALSO refuses
    // 8 -> 16 until P = 8 is actually in force via mark_block_final!
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 4_080,
        },
    );
    for disallowed_p in [9, 12, 15] {
        assert_refused(
            &mut net,
            slot,
            prev,
            AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: disallowed_p,
            },
        );
    }
    let premature_16 = change(
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );
    assert!(!net.nodes[1].eligible(&premature_16));

    // Finalize slots 1..=4 on chain so P = 8 and U_cap = 4_080 are now in force; then Slot 5:
    // raise P: 8 -> 16.
    finalize_through(&mut net, 4);
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    );
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 4_079,
        },
    );
    finalize_through(&mut net, slot - 1);

    // Slot 6: decrease P: 16 -> 5 (decreases within bounds allowed).
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 5,
        },
    );
    finalize_through(&mut net, slot - 1);
    // At P = 5: increasing 5 -> 8 is refused (must drop to 4 before stepping 4 -> 8).
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    );

    // Slot 7: decrease P: 5 -> 1; increases <= 4 (1 -> 2/3/4) are allowed, 1 -> 8 refused.
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 1,
        },
    );
    finalize_through(&mut net, slot - 1);
    for allowed_p in [2, 3, 4] {
        assert!(net.nodes[0].slot_state().is_eligible(
            &built_in,
            &AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: allowed_p,
            },
        ));
    }
    for disallowed_from_1 in 5..=16 {
        assert_refused(
            &mut net,
            slot,
            prev,
            AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: disallowed_from_1,
            },
        );
    }

    // Verify 2 -> 4 and 3 -> 4 allowed, while 2 -> 8 and 3 -> 8 are refused.
    for low_p in [2u64, 3u64] {
        let low_cat = RuleCatalog::built_in_with_pq_quota(low_p, 4_080).unwrap();
        let low_eng = SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            make_genesis(low_cat.clone()),
            &|_| true,
        )
        .unwrap();
        assert!(low_eng.slot_state().is_eligible(
            &low_cat,
            &AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 4,
            },
        ));
        assert!(!low_eng.slot_state().is_eligible(
            &low_cat,
            &AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: 8,
            },
        ));
    }

    // Slot 8: lower U_cap: 4_080 -> 256 (allowed at P = 1); then P: 1 -> 2 fails coupling (256 < 510).
    ratify(
        &mut net,
        &mut slot,
        &mut prev,
        &mut time,
        AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 256,
        },
    );
    assert_refused(
        &mut net,
        slot,
        prev,
        AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 2,
        },
    );

    // Once `rules_known` becomes false (e.g. after an unknown setting ratifies), PQ quota
    // setting support is refused while validator and coin-key support stay eligible (COB-13).
    let mut degraded = net.nodes[0].slot_state().clone();
    degraded.rules_known = false;
    assert!(!degraded.is_eligible(
        &built_in,
        &AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 1_024,
        },
    ));
    assert!(!degraded.is_eligible(
        &built_in,
        &AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 4,
        },
    ));
    assert!(degraded.is_eligible(
        &built_in,
        &AmendmentBody::RemoveCoinKey {
            dealer: six().ids[0],
            key: coin_key(0),
        },
    ));
}

#[test]
fn followup_956_2_slots_engine_checks_pq_proof_step_against_in_force_value() {
    let cat = RuleCatalog::built_in_with_pq_quota(4, 4_080).unwrap();
    let make_genesis = |catalog: RuleCatalog| GenesisConfig {
        catalog,
        ..genesis()
    };
    let mut net = Network::new();
    net.nodes = (0..6)
        .map(|i| {
            SlotsEngine::new(
                uniform(i),
                &six().keys[i],
                &six().public,
                make_genesis(cat.clone()),
                &|_| true,
            )
            .unwrap()
        })
        .collect();

    // Slot 1 ratifies P = 8 (valid single step from in-force 4).
    let a1 = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    };
    net.propose(0, &a1);
    net.drain();
    for i in 0..6 {
        net.tick(i, STEP);
    }
    net.settle(1, false, false);
    assert_eq!(net.nodes[0].slot_state().settings[PQ_MAX_PROOFS_SETTING], 8);

    // BEFORE slot 1 is finalized on chain (mark_block_final), proposing P = 16 in slot 2
    // MUST be refused (zero ECHO even after operator_yes) because the value in force is still 4!
    let a2 = Amendment {
        chain: chain(),
        slot: 2,
        previous: a1.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    };
    assert!(
        net.nodes[0].operator_yes(a2.clone()).unwrap().is_empty() && !net.nodes[0].supports(&a2),
        "must refuse 8 -> 16 before P = 8 is in force via mark_block_final"
    );

    // Once a finalized block lists slot 1 (P = 8 is now in force!), slot 2 (P = 16) IS eligible,
    // and the early `operator_yes` activates AUTOMATICALLY on the very next `tick` (no second
    // `operator_yes` call needed) AND survives cold snapshot recovery (`from_stored_state_at`).
    let v1 = net.nodes[0].ratified()[&1];
    net.nodes[0].mark_block_final(STEP, [(1, v1)]).unwrap();
    assert!(
        net.nodes[0].eligible(&a2),
        "must accept 8 -> 16 as eligible once P = 8 is in force"
    );
    let _ = net.nodes[0].tick(STEP).unwrap();
    assert!(
        net.nodes[0].supports(&a2),
        "early operator_yes must activate automatically on tick once P = 8 is in force"
    );
    let stored = net.nodes[0].stored_state();
    let (reloaded, sends) = SlotsEngine::from_stored_state_at(
        make_genesis(cat.clone()),
        &six().keys[0],
        &six().public,
        &stored,
        &|_| true,
        STEP,
    )
    .unwrap();
    assert!(sends.is_empty());
    assert_eq!(
        reloaded.full_memory_snapshot(),
        net.nodes[0].full_memory_snapshot(),
        "in_force_through and in_force_pq_proofs must survive cold snapshot recovery"
    );

    // Late RuleSwitch holding P = 8 behind COB-15/COB-17 delay W + D:
    // - Block 1 at X = 2 * STEP + W, Z = 2 * STEP lists [slot 1: RuleSwitch, slot 2: P = 8].
    //   Because X < T_switch + W + D, RuleSwitch and P = 8 are still held -> P = 16 blocked.
    // - Block 2 at X = T_switch + W + D with Z STILL 2 * STEP puts both switch and P = 8 in
    //   force immediately -> P = 16 MUST become eligible immediately (not wait another D for
    //   Z to reach T_switch + D!), and cold recovery must agree!
    let mut delayed_cat = cat;
    delayed_cat.switches.insert("gate".into(), false);
    let w_delay = 2 * STEP;
    let d_delay = 4 * STEP;
    let delayed_genesis = GenesisConfig {
        find_delay_ms: w_delay,
        rule_switch_delay_ms: d_delay,
        catalog: delayed_cat,
        ..genesis()
    };
    let mut dnet = Network::new();
    dnet.nodes = (0..6)
        .map(|i| {
            SlotsEngine::new(
                uniform(i),
                &six().keys[i],
                &six().public,
                delayed_genesis.clone(),
                &|_| true,
            )
            .unwrap()
        })
        .collect();
    let sw = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::RuleSwitch {
            name: "gate".into(),
            enabled: true,
        },
    };
    dnet.propose(0, &sw);
    dnet.drain();
    for i in 0..6 {
        dnet.tick(i, STEP);
    }
    dnet.settle(1, false, false);
    let p8 = Amendment {
        chain: chain(),
        slot: 2,
        previous: sw.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    };
    dnet.propose(0, &p8);
    dnet.drain();
    for i in 0..6 {
        dnet.tick(i, 2 * STEP);
    }
    dnet.settle(2, false, false);
    let p16 = Amendment {
        chain: chain(),
        slot: 3,
        previous: p8.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    };
    let v_sw = dnet.nodes[0].ratified()[&1];
    let v_p8 = dnet.nodes[0].ratified()[&2];
    // Block 1: X = 2 * STEP + W < T_switch + W + D (= 7 * STEP) -> still held!
    dnet.nodes[0]
        .mark_block_final_at(2 * STEP + w_delay, 2 * STEP, [(1, v_sw), (2, v_p8)])
        .unwrap();
    assert!(
        !dnet.nodes[0].eligible(&p16),
        "must keep 8 -> 16 blocked while P = 8 is still held behind a late RuleSwitch"
    );
    // Block 2: X reaches T_switch + W + D while Z stays at 2 * STEP (does NOT wait D for Z!).
    dnet.nodes[0]
        .mark_block_final_at(v_sw.time + w_delay + d_delay, 2 * STEP, [])
        .unwrap();
    assert!(
        dnet.nodes[0].eligible(&p16),
        "must allow 8 -> 16 as soon as final block X >= T_switch + W + D even when Z < T_switch + D"
    );
    let (restored, rec_sends) = SlotsEngine::from_stored_state_at(
        delayed_genesis,
        &six().keys[0],
        &six().public,
        &dnet.nodes[0].stored_state(),
        &|_| true,
        v_sw.time + w_delay + d_delay,
    )
    .unwrap();
    assert!(rec_sends.is_empty());
    assert!(restored.eligible(&p16));
}

#[test]
fn followup_956_3_out_of_range_ratified_setting_sets_rules_known_false() {
    let built_in = RuleCatalog::built_in();
    let mut wide = RuleCatalog::default();
    wide.settings.insert(
        PQ_MAX_PROOFS_SETTING.into(),
        SettingRule {
            initial: 4,
            min: 1,
            max: 64,
            required_switch: None,
            widened: None,
        },
    );
    wide.settings.insert(
        PQ_MAX_VERIFY_UNITS_SETTING.into(),
        SettingRule {
            initial: 1_024,
            min: 256,
            max: 16_384,
            required_switch: None,
            widened: None,
        },
    );
    let make_genesis = |catalog: RuleCatalog| GenesisConfig {
        catalog,
        ..genesis()
    };

    // Build a valid quorum proof for P = 32 (outside built-in [1, 16]) on a solo/six node.
    let a = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 32,
        },
    };
    let v = val(&a, STEP);
    let mut local = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        make_genesis(built_in),
        &|_| true,
    )
    .unwrap();
    assert!(local.slot_state().rules_known);
    // Deliver text + full quorum proof for slot 1 (P = 32).
    local.receive(&frame(1, 1, Init(a.clone()))).unwrap();
    for body in [
        ValueFinish { round: 1, value: v },
        BinaryMessage::Finish { bit: true }.into_body(1),
        finish(false),
        accept(v),
    ] {
        for i in 1..=4 {
            local.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(local.slot_state().applied_through, 1);
    assert_eq!(local.slot_state().settings[PQ_MAX_PROOFS_SETTING], 32);
    assert!(
        !local.slot_state().rules_known,
        "ratifying out-of-range P = 32 must set rules_known = false"
    );
    // Test an otherwise-eligible setting WITH operator_yes: on old code where
    // `rules_known` stayed `true`, `eligible(&valid_next)` and `supports(&valid_next)`
    // would BOTH be `true` (P = 4 is a valid decrease from 32 and (4, 1024) is valid!).
    let valid_next = Amendment {
        chain: chain(),
        slot: 2,
        previous: a.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 4,
        },
    };
    local.operator_yes(valid_next.clone()).unwrap();
    assert!(
        !local.eligible(&valid_next),
        "rules_known = false must make an otherwise-valid setting ineligible"
    );
    assert!(
        !local.supports(&valid_next),
        "rules_known = false must stop support even after operator_yes"
    );
}

#[test]
fn review_964_point1_mark_block_final_activates_queued_yes_without_prune_halt() {
    let cat = RuleCatalog::built_in_with_pq_quota(4, 4_080).unwrap();
    let make_genesis = |catalog: RuleCatalog| GenesisConfig {
        catalog,
        ..genesis()
    };
    let mut net = Network::new();
    net.nodes = (0..6)
        .map(|i| {
            SlotsEngine::new(
                uniform(i),
                &six().keys[i],
                &six().public,
                make_genesis(cat.clone()),
                &|_| true,
            )
            .unwrap()
        })
        .collect();

    // Slot 1 raises P: 4 -> 8 and is ratified (in_force is still 4).
    let p8 = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    };
    net.propose(0, &p8);
    net.drain();
    for i in 0..6 {
        net.tick(i, STEP);
    }
    net.settle(1, false, false);
    let v1 = net.nodes[0].ratified()[&1];

    // Operator says yes to P = 16 for slot 2 AND INIT arrives before slot 1 is final.
    let p16 = Amendment {
        chain: chain(),
        slot: 2,
        previous: p8.digest().unwrap(),
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    };
    net.nodes[0].operator_yes(p16.clone()).unwrap();
    let init_p16 = frame(1, 2, Init(p16.clone()));
    net.nodes[0].receive(&init_p16).unwrap();
    assert!(
        !net.nodes[0].supports(&p16),
        "before mark_block_final, 8 -> 16 must not be supported yet"
    );

    // Final block lists slot 1 (with NO tick in between).
    let _ = net.nodes[0].mark_block_final(STEP, [(1, v1)]).unwrap();

    // 1. Live state and cold recovery MUST be equal immediately after mark_block_final.
    let stored = net.nodes[0].stored_state();
    let (recovered, rec_sends) = SlotsEngine::from_stored_state_at(
        make_genesis(cat.clone()),
        &six().keys[0],
        &six().public,
        &stored,
        &|_| true,
        STEP,
    )
    .unwrap();
    assert!(
        rec_sends.is_empty(),
        "cold recovery right after mark_block_final must not emit unexpected sends: {rec_sends:?}"
    );
    assert_eq!(
        net.nodes[0].stored_state(),
        recovered.stored_state(),
        "live state and from_stored_state_at must match right after mark_block_final"
    );

    // 2. prune_finalized() immediately after mark_block_final MUST NOT fail with InconsistentLog!
    net.nodes[0].prune_finalized().unwrap();

    // 3. Audit edge case: if slot 2 (P = 16) is ratified via peer proof AFTER operator_yes(P = 16)
    //    and INIT(P = 16) arrived while P = 8 was NOT yet in force, committing Block 1 later MUST
    //    NOT emit an unexpected ECHO on cold recovery or fail prune_finalized()!
    let mut node_b = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        make_genesis(cat.clone()),
        &|_| true,
    )
    .unwrap();
    for f in net.nodes[0].slot_proof(1).unwrap().frames {
        let _ = node_b.receive(&f).unwrap();
    }
    node_b.receive(&frame(1, 1, Init(p8.clone()))).unwrap();
    assert_eq!(node_b.slot_state().applied_through, 1);
    node_b.operator_yes(p16.clone()).unwrap();
    node_b.receive(&init_p16).unwrap();
    // Ratify slot 2 via peer proof BEFORE Block 1 lists slot 1.
    let v2 = val(&p16, 2 * STEP);
    for body in [
        ValueFinish {
            round: 1,
            value: v2,
        },
        BinaryMessage::Finish { bit: true }.into_body(1),
        finish(false),
        accept(v2),
    ] {
        for i in 1..=4 {
            let _ = node_b.receive(&frame(i, 2, body.clone())).unwrap();
        }
    }
    assert_eq!(node_b.slot_state().applied_through, 2);
    // Now Block 1 lists slot 1: live, cold recovery, and prune_finalized must all agree with 0 sends!
    let sends = node_b.mark_block_final(STEP, [(1, v1)]).unwrap();
    assert!(sends.is_empty());
    let (rec_b, rec_b_sends) = SlotsEngine::from_stored_state_at(
        make_genesis(cat),
        &six().keys[0],
        &six().public,
        &node_b.stored_state(),
        &|_| true,
        STEP,
    )
    .unwrap();
    assert!(rec_b_sends.is_empty());
    assert_eq!(node_b.stored_state(), rec_b.stored_state());
    node_b.prune_finalized().unwrap();
}

#[test]
fn review_964_r2_point1_single_open_change_per_pq_setting_and_restart_parity() {
    let ratify_slot = |eng: &mut SlotsEngine<'_>, a: &Amendment, t: u64| -> Value {
        let v = val(a, t);
        let _ = eng.receive(&frame(1, a.slot, Init(a.clone()))).unwrap();
        for body in [
            ValueFinish { round: 1, value: v },
            BinaryMessage::Finish { bit: true }.into_body(1),
            finish(false),
            accept(v),
        ] {
            for i in 1..=4 {
                let _ = eng.receive(&frame(i, a.slot, body.clone())).unwrap();
            }
        }
        v
    };

    // Subcase A: From (8, 4_080), ratify Slot 1 = P -> 4 (open, NOT yet final).
    // A second open change of P (8, 16, or 2) MUST be refused, while one open change
    // of U_cap (1_024) IS allowed simultaneously (combined pair (4, 1_024)).
    let cat_a = RuleCatalog::built_in_with_pq_quota(8, 4_080).unwrap();
    let gen_a = GenesisConfig {
        catalog: cat_a.clone(),
        ..genesis()
    };
    let mut eng_a = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        gen_a.clone(),
        &|_| true,
    )
    .unwrap();
    let p4 = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 4,
        },
    };
    let v1 = ratify_slot(&mut eng_a, &p4, STEP);
    let d1 = p4.digest().unwrap();
    for second_p in [2u64, 8, 16] {
        let a2 = Amendment {
            chain: chain(),
            slot: 2,
            previous: d1,
            body: AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value: second_p,
            },
        };
        assert!(
            !eng_a.eligible(&a2),
            "second open P={second_p} change must be refused while Slot 1 (P=4) is open"
        );
    }
    let u1024 = Amendment {
        chain: chain(),
        slot: 2,
        previous: d1,
        body: AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 1_024,
        },
    };
    assert!(
        eng_a.eligible(&u1024),
        "one open U_cap change must be allowed alongside open P=4 (combined pair (4, 1024))"
    );

    // Queue operator_yes for Slot 2 = P -> 8 and receive INIT while Slot 1 (P=4) is open:
    // no ECHO yet; once Block 1 puts P=4 in force, mark_block_final emits ECHO and matches restart.
    let p8 = Amendment {
        chain: chain(),
        slot: 2,
        previous: d1,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    };
    assert!(eng_a.operator_yes(p8.clone()).unwrap().is_empty());
    assert!(eng_a
        .receive(&frame(1, 2, Init(p8.clone())))
        .unwrap()
        .is_empty());
    assert!(!eng_a.supports(&p8));
    let (rec_before, sends_before) = SlotsEngine::from_stored_state_at(
        gen_a.clone(),
        &six().keys[0],
        &six().public,
        &eng_a.stored_state(),
        &|_| true,
        STEP,
    )
    .unwrap();
    assert!(sends_before.is_empty());
    assert_eq!(eng_a.stored_state(), rec_before.stored_state());

    let sends_after = eng_a.mark_block_final(STEP, [(1, v1)]).unwrap();
    assert!(
        !sends_after.is_empty(),
        "putting Slot 1 (P=4) in force must activate queued Slot 2 (P=8) and emit ECHO"
    );
    assert!(eng_a.supports(&p8));
    // Meanwhile 4 -> 16 stays ineligible after P=4 takes effect (step measured from in-force 4).
    let p16 = Amendment {
        chain: chain(),
        slot: 2,
        previous: d1,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 16,
        },
    };
    assert!(!eng_a.eligible(&p16));
    let (rec_after, rec_sends) = SlotsEngine::from_stored_state_at(
        gen_a,
        &six().keys[0],
        &six().public,
        &eng_a.stored_state(),
        &|_| true,
        STEP,
    )
    .unwrap();
    assert!(rec_sends.is_empty());
    assert_eq!(eng_a.stored_state(), rec_after.stored_state());
    eng_a.prune_finalized().unwrap();

    // Subcase B: Single open change for `pq_max_verify_units_per_block_v1` (with in_force P
    // unchanged!): from (4, 1_024), ratify Slot 1 = U -> 2_040 (open).
    // Slot 2 = U -> 4_080 is refused until Block 1 puts Slot 1 in force; Slot 2 = P -> 8 IS allowed.
    let cat_b = RuleCatalog::built_in();
    let gen_b = GenesisConfig {
        catalog: cat_b,
        ..genesis()
    };
    let mut eng_b = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        gen_b.clone(),
        &|_| true,
    )
    .unwrap();
    let u2040 = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 2_040,
        },
    };
    let vb1 = ratify_slot(&mut eng_b, &u2040, STEP);
    let db1 = u2040.digest().unwrap();
    let u4080 = Amendment {
        chain: chain(),
        slot: 2,
        previous: db1,
        body: AmendmentBody::Setting {
            name: PQ_MAX_VERIFY_UNITS_SETTING.into(),
            value: 4_080,
        },
    };
    let p8_pair = Amendment {
        chain: chain(),
        slot: 2,
        previous: db1,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 8,
        },
    };
    assert!(
        eng_b.eligible(&p8_pair),
        "P -> 8 must be allowed alongside open U -> 2_040 (combined pair (8, 2_040))"
    );
    assert!(
        !eng_b.eligible(&u4080),
        "second open U_cap change must be refused while Slot 1 (U=2_040) is open"
    );
    assert!(eng_b.operator_yes(u4080.clone()).unwrap().is_empty());
    assert!(eng_b
        .receive(&frame(1, 2, Init(u4080.clone())))
        .unwrap()
        .is_empty());
    assert!(!eng_b.supports(&u4080));
    let u_sends = eng_b.mark_block_final(STEP, [(1, vb1)]).unwrap();
    assert!(
        !u_sends.is_empty(),
        "putting Slot 1 (U=2_040) in force must activate queued Slot 2 (U=4_080) even when in_force P is unchanged"
    );
    assert!(eng_b.supports(&u4080));
    let (rec_b, rec_b_sends) = SlotsEngine::from_stored_state_at(
        gen_b,
        &six().keys[0],
        &six().public,
        &eng_b.stored_state(),
        &|_| true,
        STEP,
    )
    .unwrap();
    assert!(rec_b_sends.is_empty());
    assert_eq!(eng_b.stored_state(), rec_b.stored_state());
    eng_b.prune_finalized().unwrap();
}

#[test]
fn review_964_r2_point2b_removed_coin_key_loses_allowance_on_final_block_before_prune() {
    let mut g = genesis();
    // Node 0's view trusts only validators 0..5; validator 5 is outside the view and
    // is solely the dealer of key2 (while key0 is held only by 0..5).
    let key0 = coin_key(0);
    let key2 = coin_key(2);
    g.initial_coin_keys =
        BTreeSet::from([(six().ids[0], key0.clone()), (six().ids[5], key2.clone())]);
    g.initial_coin_subsets = BTreeMap::from([(key0.clone(), vec![subset(&six().ids[..5], 1, 4)])]);
    let v0 = view(six().ids[0], vec![subset(&six().ids[..5], 1, 4)]);
    let mut eng = SlotsEngine::new(v0, &six().keys[0], &six().public, g, &|_| true).unwrap();
    assert!(!eng.active_view_members().contains(&six().ids[5]));
    assert!(
        eng.active_coin_participants().contains(&six().ids[5]),
        "active coin key dealer must be in active_coin_participants"
    );

    // Slot 1 ratifies RemoveCoinKey(dealer=5, key2), NOT yet listed in a final block.
    let remove = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::RemoveCoinKey {
            dealer: six().ids[5],
            key: key2,
        },
    };
    let v1 = val(&remove, STEP);
    eng.receive(&frame(1, 1, Init(remove))).unwrap();
    for body in [
        ValueFinish {
            round: 1,
            value: v1,
        },
        BinaryMessage::Finish { bit: true }.into_body(1),
        finish(false),
        accept(v1),
    ] {
        for i in 1..=4 {
            let _ = eng.receive(&frame(i, 1, body.clone())).unwrap();
        }
    }
    assert_eq!(eng.slot_state().applied_through, 1);
    assert!(
        eng.slot_state().coin_keys.contains(&(six().ids[0], key0))
            && eng.slot_state().coin_keys.len() == 1
    );
    assert!(
        eng.active_coin_participants().contains(&six().ids[5]),
        "before final block lists removal, removed coin key dealer keeps allowance"
    );

    // Final block lists Slot 1 WITHOUT calling prune_finalized(): dealer 5 MUST lose the
    // larger allowance immediately (COB-9 (d)).
    eng.mark_block_final(STEP, [(1, v1)]).unwrap();
    assert!(!eng.is_pruned(1));
    assert!(
        !eng.active_coin_participants().contains(&six().ids[5]),
        "removed coin key must lose larger allowance as soon as final block lists removal"
    );
}

#[test]
fn review_964_r2_point3_slot_state_apply_sets_rules_known_false_on_illegal_pq_step_and_out_of_range(
) {
    let ratify_slot1 = |catalog: RuleCatalog, value: u64| -> SlotsEngine<'static> {
        let a = Amendment {
            chain: chain(),
            slot: 1,
            previous: START,
            body: AmendmentBody::Setting {
                name: PQ_MAX_PROOFS_SETTING.into(),
                value,
            },
        };
        let v = val(&a, STEP);
        let mut local = SlotsEngine::new(
            uniform(0),
            &six().keys[0],
            &six().public,
            GenesisConfig {
                catalog,
                ..genesis()
            },
            &|_| true,
        )
        .unwrap();
        local.receive(&frame(1, 1, Init(a))).unwrap();
        for body in [
            ValueFinish { round: 1, value: v },
            BinaryMessage::Finish { bit: true }.into_body(1),
            finish(false),
            accept(v),
        ] {
            for i in 1..=4 {
                local.receive(&frame(i, 1, body.clone())).unwrap();
            }
        }
        assert_eq!(local.slot_state().applied_through, 1);
        local
    };

    // Illegal step 4 -> 16 (even within 1..=16 and with U_cap = 4_080) MUST set rules_known = false
    // in SlotState::apply (fails on `main` where SlotState::apply left rules_known = true!).
    let illegal_step = ratify_slot1(RuleCatalog::built_in_with_pq_quota(4, 4_080).unwrap(), 16);
    assert!(
        !illegal_step.slot_state().rules_known,
        "illegal 4 -> 16 PQ proof step must set rules_known = false in SlotState::apply"
    );
    let follow_setting = Amendment {
        chain: chain(),
        slot: 2,
        previous: illegal_step.slot_state().previous,
        body: AmendmentBody::Setting {
            name: PQ_MAX_PROOFS_SETTING.into(),
            value: 4,
        },
    };
    assert!(
        !illegal_step.eligible(&follow_setting),
        "rules_known = false must block subsequent setting support"
    );

    // Out-of-range value 4 -> 32 MUST also set rules_known = false in SlotState::apply.
    let out_of_range = ratify_slot1(RuleCatalog::built_in(), 32);
    assert!(
        !out_of_range.slot_state().rules_known,
        "out-of-range PQ proof value 32 must set rules_known = false in SlotState::apply"
    );

    // Contrast: unchanged value 4 -> 4 keeps rules_known = true.
    let unchanged = ratify_slot1(RuleCatalog::built_in(), 4);
    assert!(
        unchanged.slot_state().rules_known,
        "unchanged 4 -> 4 amendment must keep rules_known = true"
    );
}

#[test]
fn in_window_check_fast_paths_skip_reparse_and_preserve_portion_checks() {
    use crate::v2::sync::{OpenPortion, PortionFrame};
    use crate::v2::wire::MAX_MESSAGE_BYTES;

    let mut local = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(),
        &|_| true,
    )
    .unwrap();
    let mut peer = SlotsEngine::new(
        uniform(1),
        &six().keys[1],
        &six().public,
        genesis(),
        &|_| true,
    )
    .unwrap();
    let t0 = 2 * STEP;
    local.advance_time(t0);
    peer.advance_time(t0);

    // Build a multi-pair in-window CHECK from validator 2 (trusted by both local=0 and peer=1)
    // and an out-of-window CHECK (> +2 min).
    let pairs: Vec<(u64, Digest)> = (0..2_000u64)
        .map(|i| {
            let mut d = [0u8; 48];
            d[..8].copy_from_slice(&i.to_be_bytes());
            (1, Digest(d))
        })
        .collect();
    let in_window_check = frame(
        2,
        0,
        Check {
            time: t0 + STEP,
            pairs: pairs.clone(),
        },
    );
    let out_of_window_check = frame(
        2,
        0,
        Check {
            time: t0 + MAX_FUTURE_CHECK_MS + STEP,
            pairs,
        },
    );
    let slot_vote = frame(
        2,
        1,
        Init(Amendment {
            chain: chain(),
            slot: 1,
            previous: START,
            body: AmendmentBody::Setting {
                name: "fee".into(),
                value: 1,
            },
        }),
    );

    // Admit the in-window CHECK and slot vote into both engines.
    local.receive(&in_window_check).unwrap();
    local.receive(&slot_vote).unwrap();
    peer.receive(&in_window_check).unwrap();
    peer.receive(&slot_vote).unwrap();
    assert!(peer.stored_messages().contains(&in_window_check));
    assert!(peer.stored_messages().contains(&slot_vote));

    // 1. discarded_gossip must NOT parse in-window CHECKs (fails without fast path),
    // while still parsing and returning valid out-of-window CHECKs so peer_marks observes them.
    let before_discard = local.metrics().parsed_frames;
    assert!(local
        .discarded_gossip(six().ids[1], &in_window_check)
        .is_none());
    assert_eq!(
        local.metrics().parsed_frames,
        before_discard,
        "in-window CHECK must bypass ParsedFrame::parse in discarded_gossip"
    );
    let observed = local.discarded_gossip(six().ids[1], &out_of_window_check);
    assert!(matches!(
        observed,
        Some(Message {
            body: Check { time, .. },
            ..
        }) if time == t0 + MAX_FUTURE_CHECK_MS + STEP
    ));

    // 2. answer_get_messages_with_limit must build the canonical PORTION without reparsing stored frames.
    let req_bytes = local.get_messages_request_for(six().ids[1]).unwrap();
    let req_msg = Message::decode(&req_bytes, Some(&six().public[0]), &|_| true).unwrap();
    let before_answer = peer.metrics().parsed_frames;
    let answer = peer
        .answer_get_messages_with_limit(&req_msg, MAX_MESSAGE_BYTES)
        .unwrap();
    assert_eq!(
        peer.metrics().parsed_frames,
        before_answer,
        "answer_get_messages_with_limit must compute positions without reparsing stored frames"
    );
    assert!(
        answer.iter().any(|o| o.frame == in_window_check)
            && answer.iter().any(|o| o.frame == slot_vote),
        "PORTION must include both the slot vote and the in-window CHECK"
    );

    // 3. OpenPortion::receive_portion_frame_for must take the StoredCheck fast path for the
    // already-stored CHECK while still checking keys, order, and tampering.
    let mut open = OpenPortion::new(req_msg.clone(), six().ids[1]).unwrap();
    let mut saw_stored_check = false;
    for (idx, item) in answer.iter().enumerate() {
        let is_check = item.frame == in_window_check;
        let res = open
            .receive_portion_frame_for(
                &item.frame,
                &six().public[1],
                |sender| local.known_keys().get(&sender).map(Box::as_ref),
                Some(&local),
            )
            .unwrap();
        if is_check {
            assert!(
                matches!(res, PortionFrame::StoredCheck { sender, time } if sender == six().ids[2] && time == t0 + STEP),
                "already-stored CHECK in portion should return StoredCheck (idx={idx})"
            );
            saw_stored_check = true;
        }
    }
    assert!(saw_stored_check);
    assert!(open.complete());

    // 4. Negative checks on OpenPortion::receive_portion_frame_for:
    let header_two = frame(
        1,
        0,
        Portion {
            request_digest: req_msg.digest().unwrap(),
            count: 2,
            more: 0,
        },
    );
    // (a) Missing sender key from lookup must still fail WrongSigner.
    let mut missing_key_open = OpenPortion::new(req_msg.clone(), six().ids[1]).unwrap();
    missing_key_open
        .receive_portion_frame_for(&header_two, &six().public[1], |_| None, Some(&local))
        .unwrap();
    assert_eq!(
        missing_key_open
            .receive_portion_frame_for(&in_window_check, &six().public[1], |_| None, Some(&local))
            .unwrap_err(),
        Error::WrongSigner
    );

    // (b) Wrong sender key from lookup must fall through to full verify and fail WrongSigner.
    let mut bad_key_open = OpenPortion::new(req_msg.clone(), six().ids[1]).unwrap();
    bad_key_open
        .receive_portion_frame_for(&header_two, &six().public[1], |_| None, Some(&local))
        .unwrap();
    assert_eq!(
        bad_key_open
            .receive_portion_frame_for(
                &in_window_check,
                &six().public[1],
                |_| Some(&six().public[3]),
                Some(&local),
            )
            .unwrap_err(),
        Error::WrongSigner
    );

    // (c) Duplicate / non-rising position inside the same portion must still fail InvalidValueSet.
    let mut dup_pos_open = OpenPortion::new(req_msg.clone(), six().ids[1]).unwrap();
    dup_pos_open
        .receive_portion_frame_for(&header_two, &six().public[1], |_| None, Some(&local))
        .unwrap();
    assert!(matches!(
        dup_pos_open
            .receive_portion_frame_for(
                &in_window_check,
                &six().public[1],
                |sender| local.known_keys().get(&sender).map(Box::as_ref),
                Some(&local),
            )
            .unwrap(),
        PortionFrame::StoredCheck { .. }
    ));
    assert_eq!(
        dup_pos_open
            .receive_portion_frame_for(
                &in_window_check,
                &six().public[1],
                |sender| local.known_keys().get(&sender).map(Box::as_ref),
                Some(&local),
            )
            .unwrap_err(),
        Error::InvalidValueSet
    );

    // (d) Tampered byte in the stored CHECK must fall through to full verification and fail Signature.
    let mut tampered = in_window_check.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0x01;
    let mut tampered_open = OpenPortion::new(req_msg, six().ids[1]).unwrap();
    tampered_open
        .receive_portion_frame_for(&header_two, &six().public[1], |_| None, Some(&local))
        .unwrap();
    assert!(matches!(
        tampered_open.receive_portion_frame_for(
            &tampered,
            &six().public[1],
            |sender| local.known_keys().get(&sender).map(Box::as_ref),
            Some(&local),
        ),
        Err(Error::Signature(_))
    ));
}

#[test]
fn stored_frame_position_matches_position_for_every_stored_kind_and_rejects_bad_prefix() {
    use crate::v2::sync::{position, stored_frame_position};
    let chain_bytes = chain().encode();
    let amend = Amendment {
        chain: chain(),
        slot: 2,
        previous: START,
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value: 5,
        },
    };
    let d = amend.digest().unwrap();
    let v = Value {
        amendment_digest: d,
        time: 2 * STEP,
    };
    let secret =
        postfiat_crypto_provider::cobalt_coin::CoinSecretShare::from_bytes(&[7u8; 32]).unwrap();
    let ck = CoinKey::new(secret.public_key().unwrap(), &|_| true).unwrap();
    let coin_tag = Digest([0x33; 48]);
    let real_sig = secret.sign_tag(&coin_tag.0).unwrap();
    let sub_d = subset(&six().ids, 1, 5).digest(&chain());
    let bodies: Vec<(u64, MessageBody)> = vec![
        (2, Init(amend.clone())),
        (
            2,
            Echo {
                proposer: six().ids[2],
                amendment_digest: d,
            },
        ),
        (
            2,
            Ready {
                proposer: six().ids[2],
                amendment_digest: d,
            },
        ),
        (
            0,
            Check {
                time: 2 * STEP,
                pairs: vec![(2, d)],
            },
        ),
        (
            2,
            Accept {
                amendment_digest: d,
                time: 2 * STEP,
            },
        ),
        (2, ValueInit { round: 1, value: v }),
        (2, ValueElect { round: 0, value: v }),
        (2, ValueFinish { round: 0, value: v }),
        (
            2,
            ValueCont {
                round: 0,
                values: vec![v],
            },
        ),
        (
            2,
            BinaryInit {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        ),
        (
            2,
            BinaryAux {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        ),
        (
            2,
            BinaryFinish {
                cob10_round: 0,
                round: 0,
                bit: true,
            },
        ),
        (
            2,
            BinaryConf {
                cob10_round: 0,
                round: 0,
                set: BitSet::Both,
            },
        ),
        (
            2,
            Share {
                tag: coin_tag,
                public_key: ck.clone(),
                subset_digest: sub_d,
                place: 1,
                share: real_sig,
            },
        ),
        (
            2,
            Coin {
                tag: coin_tag,
                public_key: ck,
                signature: real_sig,
            },
        ),
        (0, MessageBody::Amendment(amend)),
    ];
    assert_eq!(bodies.len(), 16, "must cover all 16 stored message kinds");

    let mut senders = vec![six().ids[2], six().ids[3]];
    senders.sort();
    for (slot, body) in bodies {
        let raw = frame(2, slot, body);
        let decoded = Message::decode(&raw, Some(&six().public[2]), &|_| true).unwrap();
        let digest = decoded.digest().unwrap();
        for (start, mark) in [
            (0u8, Digest([0; 48])),
            (1u8, Digest([0; 48])),
            (1u8, digest),
            (2u8, Digest([0; 48])),
            (2u8, digest),
        ] {
            let req = Message {
                chain: chain(),
                sender: six().ids[0],
                slot: 0,
                body: GetMessages {
                    first_slot: 2,
                    first_time: 2 * STEP,
                    senders: senders.clone(),
                    start,
                    mark,
                },
            };
            let expected = position(&req, six().ids[1], &decoded).unwrap();
            let actual = stored_frame_position(&req, six().ids[1], &chain_bytes, &raw).unwrap();
            assert_eq!(
                actual,
                expected,
                "stored_frame_position mismatch for code={} start={}",
                decoded.body.type_code(),
                start
            );
        }
        // Mismatched 4-byte length prefix must be rejected with Error::Length.
        let mut bad_prefix = raw.clone();
        bad_prefix[3] ^= 0x01;
        let req0 = Message {
            chain: chain(),
            sender: six().ids[0],
            slot: 0,
            body: GetMessages {
                first_slot: 1,
                first_time: STEP,
                senders: senders.clone(),
                start: 0,
                mark: Digest([0; 48]),
            },
        };
        assert_eq!(
            stored_frame_position(&req0, six().ids[1], &chain_bytes, &bad_prefix).unwrap_err(),
            Error::Length
        );
    }
}

#[test]
fn receive_portion_frame_for_works_after_pruning_and_cold_restart() {
    use crate::v2::sync::{OpenPortion, PortionFrame};
    use crate::v2::wire::MAX_MESSAGE_BYTES;

    let mut local = SlotsEngine::new(
        uniform(0),
        &six().keys[0],
        &six().public,
        genesis(),
        &|_| true,
    )
    .unwrap();
    let mut peer = SlotsEngine::new(
        uniform(1),
        &six().keys[1],
        &six().public,
        genesis(),
        &|_| true,
    )
    .unwrap();
    let t_old = STEP;
    let t_mid = 2 * STEP;
    let t_keep = 3 * STEP;
    local.advance_time(t_keep);
    peer.advance_time(t_keep);

    // Admit two older CHECKs (one dropped via slot compaction, one dropped in place via
    // ChecksDropped) plus a surviving CHECK, and ratify Slot 1 so both pruning paths shift
    // `self.frames` indices.
    let old_check = frame(
        2,
        0,
        Check {
            time: t_old,
            pairs: vec![],
        },
    );
    let mid_check = frame(
        2,
        0,
        Check {
            time: t_mid,
            pairs: vec![(1, Digest([0x55; 48]))],
        },
    );
    let keep_check = frame(
        2,
        0,
        Check {
            time: t_keep,
            pairs: vec![(2, Digest([0xaa; 48]))],
        },
    );
    let a1 = Amendment {
        chain: chain(),
        slot: 1,
        previous: START,
        body: AmendmentBody::Setting {
            name: "fee".into(),
            value: 3,
        },
    };
    let v1 = val(&a1, t_old);
    for eng in [&mut local, &mut peer] {
        eng.receive(&old_check).unwrap();
        eng.receive(&mid_check).unwrap();
        eng.receive(&keep_check).unwrap();
        eng.receive(&frame(1, 1, Init(a1.clone()))).unwrap();
        for body in [
            ValueFinish {
                round: 1,
                value: v1,
            },
            BinaryMessage::Finish { bit: true }.into_body(1),
            finish(false),
            accept(v1),
        ] {
            for i in 1..=4 {
                eng.receive(&frame(i, 1, body.clone())).unwrap();
            }
        }
    }
    // 1. Prune Slot 1 and expired CHECK at t_old (full slot compaction), keeping mid_check & keep_check.
    local.mark_block_final(t_old, [(1, v1)]).unwrap();
    local.prune_finalized().unwrap();
    assert!(local.is_pruned(1));
    assert!(!local.stored_messages().contains(&old_check));
    assert!(local.stored_messages().contains(&mid_check));
    assert!(local.stored_messages().contains(&keep_check));

    // 2. Advance final_x_ms without pruning another slot so mid_check is dropped in place
    // (PruneOutcome::ChecksDropped, zero reparsing), verifying check_frames index remapping.
    let parsed_before_in_place = local.metrics().parsed_frames;
    local.mark_block_final(t_mid, []).unwrap();
    local.prune_finalized().unwrap();
    assert_eq!(local.metrics().parsed_frames, parsed_before_in_place);
    assert!(!local.stored_messages().contains(&mid_check));
    assert!(local.stored_messages().contains(&keep_check));

    let check_portion = |eng: &SlotsEngine<'_>| {
        let req_bytes = eng.get_messages_request_for(six().ids[1]).unwrap();
        let req_msg = Message::decode(&req_bytes, Some(&six().public[0]), &|_| true).unwrap();
        let answer = peer
            .answer_get_messages_with_limit(&req_msg, MAX_MESSAGE_BYTES)
            .unwrap();
        let mut open = OpenPortion::new(req_msg, six().ids[1]).unwrap();
        let mut saw_stored = false;
        for item in &answer {
            let res = open
                .receive_portion_frame_for(
                    &item.frame,
                    &six().public[1],
                    |sender| eng.known_keys().get(&sender).map(Box::as_ref),
                    Some(eng),
                )
                .unwrap();
            if item.frame == keep_check {
                assert!(matches!(
                    res,
                    PortionFrame::StoredCheck { sender, time }
                        if sender == six().ids[2] && time == t_keep
                ));
                saw_stored = true;
            }
        }
        assert!(saw_stored);
        assert!(open.complete());
    };

    // 1. After slot pruning + expired CHECK removal (`check_frames` re-indexed).
    check_portion(&local);

    // 2. After cold restart from snapshot (`SlotsEngine::from_stored_state`).
    let snapshot = local.stored_state();
    let (restarted, _) = SlotsEngine::from_stored_state(
        genesis(),
        &six().keys[0],
        &six().public,
        &snapshot,
        &|_| true,
    )
    .unwrap();
    assert!(restarted.is_pruned(1));
    check_portion(&restarted);
}
