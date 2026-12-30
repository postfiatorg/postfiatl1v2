//! COB-10 and Value.lean. Values and both kinds of coin are external inputs.
//! Each reached round stays active until the first affirmative question decides.

use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::ops::Bound;
use std::sync::Arc;

use postfiat_crypto_provider::SignatureKeyPair;

use super::binary::{self, BinaryMessage, BinaryRun, BinaryRunUndo, CoinDecision};
pub use super::broadcast::Outbound;
use super::view::Validators;
pub use super::wire::Value;
use super::wire::{
    keyring, Error, Keyring, Message, MessageBody, ParsedFrame, PublicKey, TrustView, ValidatorId,
};
use MessageBody::{ValueCont, ValueElect, ValueFinish, ValueInit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueCoinDecision {
    pub round: u32,
    pub coin: [u8; 48],
    pub est: Value,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Transition {
    pub changed: bool,
    pub sent: Vec<MessageBody>,
    pub binary_decision: Option<(u32, CoinDecision)>,
    pub value_decision: Option<ValueCoinDecision>,
}

impl Transition {
    fn binary(&mut self, round: u32, step: binary::Transition) {
        self.changed |= step.changed;
        if let Some(d) = step.decision {
            self.binary_decision = Some((round, d));
        }
        self.sent
            .extend(step.sent.into_iter().map(|m| m.into_body(round)));
    }
}

#[test]
fn cob_5_later_binary_sends_preserve_the_pending_coin_write() {
    let d = CoinDecision {
        round: 2,
        coin: true,
        est: false,
    };
    let mut step = Transition::default();
    step.binary(
        1,
        binary::Transition {
            decision: Some(d),
            ..Default::default()
        },
    );
    step.binary(
        2,
        binary::Transition {
            sent: vec![BinaryMessage::Init {
                round: 0,
                bit: true,
            }],
            ..Default::default()
        },
    );
    assert_eq!(step.binary_decision, Some((1, d)));
}

type Votes = BTreeMap<ValidatorId, Value>;
type ContVotes = BTreeMap<Arc<[Value]>, Validators>;

// A conflicting second vote is ignored live. An unordered store with
// both versions cannot establish which vote was counted.
fn record(votes: &mut Votes, sender: ValidatorId, value: Value) -> Result<bool, Error> {
    match votes.entry(sender) {
        Entry::Vacant(entry) => {
            entry.insert(value);
            Ok(true)
        }
        Entry::Occupied(entry) if *entry.get() == value => Ok(false),
        Entry::Occupied(_) => Err(Error::InconsistentLog),
    }
}

fn is_subset_sorted(small: &[Value], big: &[Value]) -> bool {
    let mut i = 0;
    for value in big {
        let Some(next) = small.get(i) else {
            return true;
        };
        if next == value {
            i += 1;
        } else if next < value {
            return false;
        }
    }
    i == small.len()
}

pub(super) enum ValueRunUndoOp {
    RoundCreated(u32),
    ValueInsert(u32, Value),
    InitInsert {
        round: u32,
        value: Value,
        sender: ValidatorId,
    },
    ElectInsert(u32, ValidatorId),
    FinishInsert {
        round: u32,
        sender: ValidatorId,
        value: Value,
    },
    ContInsert {
        round: u32,
        sender: ValidatorId,
        values: Arc<[Value]>,
    },
    LastContPrev(u32, Option<Arc<[Value]>>),
    DecisionPrev(u32, Option<ValueCoinDecision>),
    QuestionCreated(u32),
    QuestionUndo(u32, BinaryRunUndo),
}

pub(super) struct ValueRunUndo {
    pub(super) prev_current: u32,
    prev_joined: usize,
    prev_next_question: u32,
    pub(super) prev_result: Option<(Value, u32)>,
    pub(super) ops: Vec<ValueRunUndoOp>,
}

impl ValueRunUndo {
    fn new(run: &ValueRun) -> Self {
        Self {
            prev_current: run.current,
            prev_joined: run.joined,
            prev_next_question: run.next_question,
            prev_result: run.result,
            ops: Vec::new(),
        }
    }

    pub(super) fn rollback(self, run: &mut ValueRun) {
        run.current = self.prev_current;
        run.joined = self.prev_joined;
        run.next_question = self.prev_next_question;
        run.result = self.prev_result;
        for op in self.ops.into_iter().rev() {
            match op {
                ValueRunUndoOp::RoundCreated(r) => {
                    run.rounds.remove(&r);
                }
                ValueRunUndoOp::ValueInsert(r, v) => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        round.values.remove(&v);
                    }
                }
                ValueRunUndoOp::InitInsert {
                    round: r,
                    value,
                    sender,
                } => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        if let Some(ids) = round.inits.get_mut(&value) {
                            ids.remove(&sender);
                            if ids.is_empty() {
                                round.inits.remove(&value);
                            }
                        }
                    }
                }
                ValueRunUndoOp::ElectInsert(r, sender) => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        round.elects.remove(&sender);
                    }
                }
                ValueRunUndoOp::FinishInsert {
                    round: r, sender, ..
                } => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        round.finishes.remove(&sender);
                    }
                }
                ValueRunUndoOp::ContInsert {
                    round: r,
                    sender,
                    values,
                } => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        let len = values.len();
                        if let Some(chain) = round.conts_by_sender.get_mut(&sender) {
                            chain.remove(&len);
                            if chain.is_empty() {
                                round.conts_by_sender.remove(&sender);
                            }
                        }
                        if let Some(by_len) = round.conts.get_mut(&len) {
                            if let Some(senders) = by_len.get_mut(&values) {
                                senders.remove(&sender);
                                if senders.is_empty() {
                                    by_len.remove(&values);
                                }
                            }
                            if by_len.is_empty() {
                                round.conts.remove(&len);
                            }
                        }
                    }
                }
                ValueRunUndoOp::LastContPrev(r, prev) => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        round.last_cont_sent = prev;
                    }
                }
                ValueRunUndoOp::DecisionPrev(r, prev) => {
                    if let Some(round) = run.rounds.get_mut(&r) {
                        round.decision = prev;
                    }
                }
                ValueRunUndoOp::QuestionCreated(r) => {
                    run.questions.remove(&r);
                }
                ValueRunUndoOp::QuestionUndo(r, bin_undo) => {
                    if let Some(q) = run.questions.get_mut(&r) {
                        bin_undo.rollback(q);
                    }
                }
            }
        }
    }
}

pub(super) struct ValueEngineUndo {
    pub(super) slot: u64,
    run_created: bool,
    pub(super) run_undo: ValueRunUndo,
    added_valid: Option<(u64, Value, bool)>,
    binary_coins_len: usize,
    value_coins_len: usize,
    stored_messages_len: usize,
}

impl ValueEngineUndo {
    pub(super) fn rollback(self, engine: &mut ValueEngine<'_>) {
        engine.stored_messages.truncate(self.stored_messages_len);
        engine.stored_binary_coins.truncate(self.binary_coins_len);
        engine.stored_value_coins.truncate(self.value_coins_len);
        if let Some((slot, val, created_set)) = self.added_valid {
            if let Some(set) = engine.stored_valid_values.get_mut(&slot) {
                set.remove(&val);
                if created_set && set.is_empty() {
                    engine.stored_valid_values.remove(&slot);
                }
            }
        }
        if let Some(run) = engine.runs.get_mut(&self.slot) {
            self.run_undo.rollback(run);
        }
        if self.run_created {
            engine.runs.remove(&self.slot);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Round {
    values: BTreeSet<Value>,
    inits: BTreeMap<Value, Validators>,
    elects: Votes,
    finishes: Votes,
    // Group by length first. Comparing nested prefixes lexicographically
    // at every level of a single tree would rescan each prefix repeatedly.
    conts: BTreeMap<usize, ContVotes>,
    conts_by_sender: BTreeMap<ValidatorId, BTreeMap<usize, Arc<[Value]>>>,
    last_cont_sent: Option<Arc<[Value]>>,
    decision: Option<ValueCoinDecision>,
}

impl Round {
    // Floods.counted. Each sender's sets form a chain by inclusion, so
    // transitivity leaves only the two neighbours to check in any order.
    fn check_cont(&self, sender: ValidatorId, values: &[Value]) -> Result<bool, Error> {
        let Some(chain) = self.conts_by_sender.get(&sender) else {
            return Ok(true);
        };
        let len = values.len();
        if let Some(old) = chain.get(&len) {
            return if old.as_ref() == values {
                Ok(false)
            } else {
                Err(Error::InconsistentLog)
            };
        }
        if chain
            .range(..len)
            .next_back()
            .is_some_and(|(_, smaller)| !is_subset_sorted(smaller, values))
            || chain
                .range((Bound::Excluded(len), Bound::Unbounded))
                .next()
                .is_some_and(|(_, larger)| !is_subset_sorted(values, larger))
        {
            return Err(Error::InconsistentLog);
        }
        Ok(true)
    }

    fn count_cont(
        &mut self,
        me: ValidatorId,
        round: u32,
        sender: ValidatorId,
        values: Vec<Value>,
        undo: Option<&mut ValueRunUndo>,
    ) -> Result<bool, Error> {
        if sender == me && values.len() < 2 {
            return Err(Error::InconsistentLog);
        }
        if !self.check_cont(sender, &values)? {
            return Ok(false);
        }
        self.insert_cont_undo(me, round, sender, values.into(), undo);
        Ok(true)
    }

    fn insert_cont_undo(
        &mut self,
        me: ValidatorId,
        round: u32,
        sender: ValidatorId,
        values: Arc<[Value]>,
        undo: Option<&mut ValueRunUndo>,
    ) {
        // Senders voting for the same set can share the map's existing key.
        let votes = self.conts.entry(values.len()).or_default().entry(values);
        let values = votes.key().clone();
        votes.or_default().insert(sender);
        let chain = self.conts_by_sender.entry(sender).or_default();
        chain.insert(values.len(), values.clone());
        if let Some(undo) = undo {
            undo.ops.push(ValueRunUndoOp::ContInsert {
                round,
                sender,
                values,
            });
            if sender == me {
                let prev = self.last_cont_sent.clone();
                self.last_cont_sent = chain.last_key_value().map(|(_, last)| last.clone());
                undo.ops.push(ValueRunUndoOp::LastContPrev(round, prev));
            }
        } else if sender == me {
            // The largest signed set was sent last, even in an unordered store.
            self.last_cont_sent = chain.last_key_value().map(|(_, last)| last.clone());
        }
    }

    fn contains_all(&self, set: &[Value]) -> bool {
        set.len() <= self.values.len() && set.iter().all(|v| self.values.contains(v))
    }

    fn good_cont(&self) -> bool {
        // If any set fits, the smallest nontrivial one from that sender fits.
        self.values.len() >= 2
            && self.conts_by_sender.values().any(|chain| {
                chain
                    .range(2..)
                    .next()
                    .is_some_and(|(_, c)| self.contains_all(c))
            })
    }

    fn voted(&self, view: &TrustView) -> bool {
        view.has_strong_support(
            &self
                .elects
                .iter()
                .filter_map(|(&id, v)| self.values.contains(v).then_some(id))
                .collect(),
        )
    }

    fn supported_finish(&self, view: &TrustView, strong: bool) -> Option<Value> {
        let mut by_value: BTreeMap<Value, Validators> = BTreeMap::new();
        for (&sender, &value) in &self.finishes {
            by_value.entry(value).or_default().insert(sender);
        }
        by_value.into_iter().find_map(|(value, ids)| {
            let supported = if strong {
                view.has_strong_support(&ids)
            } else {
                view.has_weak_support(&ids)
            };
            supported.then_some(value)
        })
    }

    fn finish(
        &mut self,
        me: ValidatorId,
        round: u32,
        value: Value,
        step: &mut Transition,
        undo: Option<&mut ValueRunUndo>,
    ) {
        if record(&mut self.finishes, me, value).unwrap_or(false) {
            if let Some(undo) = undo {
                undo.ops.push(ValueRunUndoOp::FinishInsert {
                    round,
                    sender: me,
                    value,
                });
            }
            step.sent.push(ValueFinish { round, value });
        }
    }

    // Floods.restart_fits. Own ELECT and CONT values are restored into
    // `values` on restart, so `last` is always a subset of `values`.
    fn send_cont(
        &mut self,
        view: &TrustView,
        round: u32,
        step: &mut Transition,
        undo: Option<&mut ValueRunUndo>,
    ) -> Result<bool, Error> {
        if let Some(last) = &self.last_cont_sent {
            debug_assert!(self.contains_all(last));
            if last.len() == self.values.len() {
                return Ok(true);
            }
        }
        let values: Vec<_> = self.values.iter().copied().collect();
        Value::check_cont(&view.chain, &values)?;
        self.insert_cont_undo(
            view.owner,
            round,
            view.owner,
            Arc::from(values.as_slice()),
            undo,
        );
        step.sent.push(ValueCont { round, values });
        Ok(true)
    }

    fn ready(&self, view: &TrustView) -> bool {
        self.last_cont_sent.is_some()
            && self.conts.range(2..=self.values.len()).any(|(_, sets)| {
                sets.iter()
                    .any(|(c, senders)| view.has_strong_support(senders) && self.contains_all(c))
            })
    }

    fn evaluate(
        &mut self,
        view: &TrustView,
        round: u32,
        question: &mut BinaryRun,
        step: &mut Transition,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<(), Error> {
        let me = view.owner;
        // 1–2. Elect on the first insertion. If recovery finds multiple
        // values but no stored ELECT, use the first in canonical order.
        if let Some(&value) = self.values.first() {
            if let Entry::Vacant(entry) = self.elects.entry(me) {
                entry.insert(value);
                if let Some(u) = undo.as_deref_mut() {
                    u.ops.push(ValueRunUndoOp::ElectInsert(round, me));
                }
                step.sent.push(ValueElect { round, value });
            }
            if self.voted(view) {
                if self.values.len() == 1 {
                    self.finish(me, round, value, step, undo.as_deref_mut());
                } else {
                    self.send_cont(view, round, step, undo.as_deref_mut())?;
                }
            }
        }

        // 3. Never change a question's input. Local CONT counts before input.
        if question.output().is_none() && question.current_round().is_none() {
            if self.supported_finish(view, true).is_some() {
                let (qstep, qundo) = if undo.is_some() {
                    question.input_undo(true)?
                } else {
                    (question.input(true)?, None)
                };
                if let (Some(u), Some(qu)) = (undo.as_deref_mut(), qundo) {
                    u.ops.push(ValueRunUndoOp::QuestionUndo(round, qu));
                }
                step.binary(round, qstep);
            } else if self.good_cont() && self.send_cont(view, round, step, undo.as_deref_mut())? {
                let (qstep, qundo) = if undo.is_some() {
                    question.input_undo(false)?
                } else {
                    (question.input(false)?, None)
                };
                if let (Some(u), Some(qu)) = (undo.as_deref_mut(), qundo) {
                    u.ops.push(ValueRunUndoOp::QuestionUndo(round, qu));
                }
                step.binary(round, qstep);
            }
        }

        // 4–5. FINISH can be relayed without entry or local validity.
        match question.output() {
            Some(true) if !self.finishes.contains_key(&me) => {
                if let Some(value) = self.supported_finish(view, false) {
                    self.finish(me, round, value, step, undo.as_deref_mut());
                }
            }
            Some(false) if self.good_cont() => {
                self.send_cont(view, round, step, undo)?;
            }
            _ => {}
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValueRun {
    view: Arc<TrustView>,
    rounds: BTreeMap<u32, Round>,
    questions: BTreeMap<u32, BinaryRun>,
    // Buffered peer mail does not advance COB-10. Only joining a value
    // starts a round (step 7), even when questions complete out of order.
    current: u32,
    joined: usize,
    // First question not yet known to have output `false` in the contiguous
    // prefix 0..next_question. Keeps `check_result` O(1) after many false rounds.
    next_question: u32,
    result: Option<(Value, u32)>,
}

impl ValueRun {
    pub fn new(view: impl Into<Arc<TrustView>>) -> Self {
        Self {
            view: view.into(),
            rounds: BTreeMap::from([(0, Round::default())]),
            questions: BTreeMap::new(),
            current: 0,
            joined: 0,
            next_question: 0,
            result: None,
        }
    }

    pub fn current_round(&self) -> u32 {
        self.current
    }

    pub fn result(&self) -> Option<(Value, u32)> {
        self.result
    }

    /// Value.values at round zero is exactly the set of valid inputs.
    pub fn valid_values(&self) -> &BTreeSet<Value> {
        &self.rounds[&0].values
    }

    pub fn values(&self, round: u32) -> Option<&BTreeSet<Value>> {
        Some(&self.rounds.get(&round)?.values)
    }

    pub(super) fn has_init_support(&self, round: u32, value: Value) -> bool {
        self.rounds
            .get(&round)
            .and_then(|r| r.inits.get(&value))
            .is_some_and(|ids| self.view.has_weak_support(ids))
    }

    pub(super) fn has_finish_support(&self, round: u32, value: Value) -> bool {
        self.question(round).and_then(BinaryRun::output) == Some(true)
            && self.rounds.get(&round).is_some_and(|r| {
                self.view.has_weak_support(
                    &r.finishes
                        .iter()
                        .filter_map(|(&id, &v)| (v == value).then_some(id))
                        .collect(),
                )
            })
    }

    #[cfg(test)]
    pub(super) fn buffered_votes(&self, sender: ValidatorId) -> (usize, usize, usize) {
        (
            self.rounds.get(&1).map_or(0, |r| r.inits.len()),
            self.rounds
                .values()
                .filter(|r| r.finishes.contains_key(&sender))
                .count(),
            self.questions
                .values()
                .filter(|q| q.finish(sender).is_some())
                .count(),
        )
    }

    pub(super) fn has_finish(&self, round: u32, sender: ValidatorId) -> bool {
        self.rounds
            .get(&round)
            .is_some_and(|r| r.finishes.contains_key(&sender))
    }

    pub(super) fn finish_values(&self, round: u32) -> Vec<Value> {
        self.rounds
            .get(&round)
            .map(|r| r.finishes.values().copied().collect())
            .unwrap_or_default()
    }

    pub fn question(&self, round: u32) -> Option<&BinaryRun> {
        self.questions.get(&round)
    }

    pub fn decision(&self, round: u32) -> Option<&ValueCoinDecision> {
        self.rounds.get(&round)?.decision.as_ref()
    }

    pub fn last_cont_sent(&self, round: u32) -> Option<&[Value]> {
        self.rounds.get(&round)?.last_cont_sent.as_deref()
    }

    pub fn awaiting_binary_coins(&self) -> Vec<(u32, u32)> {
        if self.result.is_some() {
            return Vec::new();
        }
        self.questions
            .iter()
            .filter_map(|(&r, q)| Some((r, q.awaiting_coin()?)))
            .collect()
    }

    // Strong FINISH can start a binary question before we join the value round.
    pub(super) fn coin_rounds(&self) -> impl Iterator<Item = u32> + '_ {
        self.rounds.iter().filter_map(|(&r, state)| {
            (!state.values.is_empty()
                || self
                    .question(r)
                    .and_then(BinaryRun::current_round)
                    .is_some())
            .then_some(r)
        })
    }

    pub(super) fn is_awaiting_value_coin(&self, round: u32) -> bool {
        self.result.is_none()
            && self.question(round).and_then(BinaryRun::output) == Some(false)
            && self
                .rounds
                .get(&round)
                .is_some_and(|state| state.decision.is_none() && state.ready(&self.view))
    }

    /// The first pending request, if any. Later rounds may also be ready.
    pub fn awaiting_value_coin(&self) -> Option<u32> {
        self.rounds
            .keys()
            .copied()
            .find(|&r| self.is_awaiting_value_coin(r))
    }

    pub fn awaiting_value_coins(&self) -> Vec<u32> {
        self.rounds
            .keys()
            .copied()
            .filter(|&r| self.is_awaiting_value_coin(r))
            .collect()
    }

    fn round_mut(&mut self, round: u32, undo: Option<&mut ValueRunUndo>) -> &mut Round {
        if !self.rounds.contains_key(&round) {
            if let Some(u) = undo {
                u.ops.push(ValueRunUndoOp::RoundCreated(round));
            }
        }
        self.rounds.entry(round).or_default()
    }

    fn question_mut(&mut self, round: u32, undo: Option<&mut ValueRunUndo>) -> &mut BinaryRun {
        if !self.questions.contains_key(&round) {
            if let Some(u) = undo {
                u.ops.push(ValueRunUndoOp::QuestionCreated(round));
            }
        }
        self.questions
            .entry(round)
            .or_insert_with(|| BinaryRun::new(self.view.clone()))
    }

    fn evaluate(
        &mut self,
        round: u32,
        step: &mut Transition,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<(), Error> {
        if !self.questions.contains_key(&round) {
            if let Some(u) = undo.as_deref_mut() {
                u.ops.push(ValueRunUndoOp::QuestionCreated(round));
            }
        }
        if !self.rounds.contains_key(&round) {
            if let Some(u) = undo.as_deref_mut() {
                u.ops.push(ValueRunUndoOp::RoundCreated(round));
            }
        }
        let question = self
            .questions
            .entry(round)
            .or_insert_with(|| BinaryRun::new(self.view.clone()));
        self.rounds
            .entry(round)
            .or_default()
            .evaluate(&self.view, round, question, step, undo)?;
        self.check_result();
        Ok(())
    }

    // Value.result_facts and same_round. Walk only from the first question
    // not yet known to have output false, even after many sparse or false rounds.
    fn check_result(&mut self) {
        while let Some(question) = self.questions.get(&self.next_question) {
            let round = self.next_question;
            match question.output() {
                Some(false) => {
                    let Some(next) = round.checked_add(1) else {
                        return;
                    };
                    self.next_question = next;
                }
                Some(true) => {
                    if let Some(value) = self
                        .rounds
                        .get(&round)
                        .and_then(|r| r.supported_finish(&self.view, true))
                    {
                        if self.valid_values().contains(&value) {
                            self.result = Some((value, round));
                        }
                    }
                    return;
                }
                None => return,
            }
        }
    }

    pub fn add_valid_value(&mut self, value: Value) -> Result<Transition, Error> {
        self.add_valid_value_undo(value, None)
    }

    fn add_valid_value_undo(
        &mut self,
        value: Value,
        undo: Option<&mut ValueRunUndo>,
    ) -> Result<Transition, Error> {
        let mut step = Transition::default();
        if self.result.is_none() && !self.valid_values().contains(&value) {
            step.changed = true;
            self.join(0, value, &mut step, undo)?;
        }
        Ok(step)
    }

    // 6–7. A local INIT counts immediately. Its confirmation may in turn
    // add a late value to another round whose estimate is already fixed.
    fn init(
        &mut self,
        round: u32,
        value: Value,
        step: &mut Transition,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> bool {
        let me = self.view.owner;
        if !self.rounds.contains_key(&round) {
            if let Some(u) = undo.as_deref_mut() {
                u.ops.push(ValueRunUndoOp::RoundCreated(round));
            }
        }
        let state = self.rounds.entry(round).or_default();
        let senders = state.inits.entry(value).or_default();
        if senders.insert(me) {
            if let Some(u) = undo {
                u.ops.push(ValueRunUndoOp::InitInsert {
                    round,
                    value,
                    sender: me,
                });
            }
            step.sent.push(ValueInit { round, value });
        }
        !state.values.contains(&value) && self.view.has_strong_support(senders)
    }

    fn join(
        &mut self,
        mut round: u32,
        value: Value,
        step: &mut Transition,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<(), Error> {
        loop {
            let state = self.round_mut(round, undo.as_deref_mut());
            if !state.values.insert(value) {
                return Ok(());
            }
            if let Some(u) = undo.as_deref_mut() {
                u.ops.push(ValueRunUndoOp::ValueInsert(round, value));
            }
            self.current = self.current.max(round);
            self.joined += 1;
            if round == 0 {
                // Late validity alone can complete a proof from a later round.
                self.check_result();
                if self.result.is_some() {
                    return Ok(());
                }
            }
            self.evaluate(round, step, undo.as_deref_mut())?;
            if self.result.is_some() || self.decision(round).is_none_or(|d| !d.passes_on(value)) {
                return Ok(());
            }
            round = round.checked_add(1).ok_or(Error::InvalidRound)?;
            if !self.init(round, value, step, undo.as_deref_mut()) {
                return Ok(());
            }
        }
    }

    fn record_value(
        &mut self,
        sender: ValidatorId,
        body: MessageBody,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<(u32, bool), Error> {
        match body {
            ValueInit { round: 0, .. } => Err(Error::InvalidRound),
            ValueInit { round, value } => {
                let state = self.round_mut(round, undo.as_deref_mut());
                let inserted = state.inits.entry(value).or_default().insert(sender);
                if inserted {
                    if let Some(u) = undo {
                        u.ops.push(ValueRunUndoOp::InitInsert {
                            round,
                            value,
                            sender,
                        });
                    }
                }
                Ok((round, inserted))
            }
            ValueElect { round, value } => {
                let state = self.round_mut(round, undo.as_deref_mut());
                let inserted = record(&mut state.elects, sender, value)?;
                if inserted {
                    if let Some(u) = undo {
                        u.ops.push(ValueRunUndoOp::ElectInsert(round, sender));
                    }
                }
                Ok((round, inserted))
            }
            ValueFinish { round, value } => {
                let state = self.round_mut(round, undo.as_deref_mut());
                let inserted = record(&mut state.finishes, sender, value)?;
                if inserted {
                    if let Some(u) = undo {
                        u.ops.push(ValueRunUndoOp::FinishInsert {
                            round,
                            sender,
                            value,
                        });
                    }
                }
                Ok((round, inserted))
            }
            ValueCont { round, values } => {
                Value::check_cont(&self.view.chain, &values)?;
                let me = self.view.owner;
                let state = self.round_mut(round, undo.as_deref_mut());
                Ok((round, state.count_cont(me, round, sender, values, undo)?))
            }
            _ => Err(Error::UnsupportedType(body.type_code())),
        }
    }

    // The engine has already authenticated the frame and checked its wire
    // invariants. Reject live duplicates and conflicts before staging a run.
    fn would_ignore(&self, sender: ValidatorId, body: &MessageBody) -> Result<bool, Error> {
        if let Some((winner, deciding)) = self.result {
            if !matches!(body, ValueFinish { .. } | MessageBody::BinaryFinish { .. })
                || !super::sync::proves(body, winner, deciding)
            {
                return Ok(true);
            }
        }
        Ok(match body {
            ValueInit { round, value } => self
                .rounds
                .get(round)
                .and_then(|r| r.inits.get(value))
                .is_some_and(|ids| ids.contains(&sender)),
            ValueElect { round, .. } => self
                .rounds
                .get(round)
                .is_some_and(|r| r.elects.contains_key(&sender)),
            ValueFinish { round, .. } => self
                .rounds
                .get(round)
                .is_some_and(|r| r.finishes.contains_key(&sender)),
            ValueCont { round, values } => self
                .rounds
                .get(round)
                .is_some_and(|r| !r.check_cont(sender, values).unwrap_or(false)),
            _ => {
                let (round, vote) = BinaryMessage::from_body(body)?;
                self.question(round)
                    .is_some_and(|q| q.would_ignore(sender, vote))
            }
        })
    }

    /// The caller authenticates the sender. The engine below does so for wire frames.
    pub fn receive(&mut self, sender: ValidatorId, body: MessageBody) -> Result<Transition, Error> {
        self.receive_undo(sender, body, None)
    }

    fn receive_undo(
        &mut self,
        sender: ValidatorId,
        body: MessageBody,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<Transition, Error> {
        let mut step = Transition::default();
        if sender == self.view.owner
            || !self.view.trusts(sender)
            || (self.result.is_some() && self.would_ignore(sender, &body)?)
        {
            return Ok(step);
        }
        let round = if matches!(body.type_code(), 6..=9) {
            let init = match body {
                ValueInit { value, .. } => Some(value),
                _ => None,
            };
            let round = match self.record_value(sender, body, undo.as_deref_mut()) {
                Ok((round, true)) => round,
                Ok((_, false)) | Err(Error::InconsistentLog) => return Ok(step),
                Err(e) => return Err(e),
            };
            step.changed = true;
            if let Some(value) = init {
                if self
                    .view
                    .has_weak_support(&self.rounds[&round].inits[&value])
                    && self.init(round, value, &mut step, undo.as_deref_mut())
                {
                    self.join(round, value, &mut step, undo)?;
                }
                return Ok(step);
            }
            round
        } else {
            let (round, message) = BinaryMessage::from_body(&body)?;
            let question = self.question_mut(round, undo.as_deref_mut());
            let closed = question.output().is_some();
            let (qstep, qundo) = if undo.is_some() {
                question.receive_undo(sender, message)?
            } else {
                (question.receive(sender, message)?, None)
            };
            if let (Some(u), Some(qu)) = (undo.as_deref_mut(), qundo) {
                u.ops.push(ValueRunUndoOp::QuestionUndo(round, qu));
            }
            step.binary(round, qstep);
            if closed {
                return Ok(step);
            }
            round
        };
        if step.changed && self.result.is_none() {
            self.evaluate(round, &mut step, undo)?;
        }
        Ok(step)
    }

    pub fn supply_binary_coin(
        &mut self,
        round: u32,
        binary_round: u32,
        coin: bool,
    ) -> Result<Transition, Error> {
        self.supply_binary_coin_undo(round, binary_round, coin, None)
    }

    fn supply_binary_coin_undo(
        &mut self,
        round: u32,
        binary_round: u32,
        coin: bool,
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<Transition, Error> {
        if self.result.is_some() {
            return Err(Error::UnexpectedCoin);
        }
        let q = self
            .questions
            .get_mut(&round)
            .ok_or(Error::UnexpectedCoin)?;
        let mut step = Transition::default();
        let (qstep, qundo) = if undo.is_some() {
            let (s, qu) = q.supply_coin_undo(binary_round, coin)?;
            (s, Some(qu))
        } else {
            (q.supply_coin(binary_round, coin)?, None)
        };
        if let (Some(u), Some(qu)) = (undo.as_deref_mut(), qundo) {
            u.ops.push(ValueRunUndoOp::QuestionUndo(round, qu));
        }
        step.binary(round, qstep);
        self.evaluate(round, &mut step, undo)?;
        Ok(step)
    }

    /// Only the live coin chooses an estimate. Later confirmations can
    /// trigger step 6 but never change that choice.
    pub fn supply_value_coin(&mut self, round: u32, coin: [u8; 48]) -> Result<Transition, Error> {
        self.supply_value_coin_undo(round, coin, None)
    }

    fn supply_value_coin_undo(
        &mut self,
        round: u32,
        coin: [u8; 48],
        mut undo: Option<&mut ValueRunUndo>,
    ) -> Result<Transition, Error> {
        if self.result.is_some() {
            return Err(Error::UnexpectedCoin);
        }
        let next = round.checked_add(1).ok_or(Error::InvalidRound)?;
        if !self.is_awaiting_value_coin(round) {
            return Err(Error::UnexpectedCoin);
        }
        let est = self.rounds[&round]
            .values
            .iter()
            .copied()
            .min_by_key(|v| v.rank(&coin))
            .ok_or(Error::UnexpectedCoin)?;
        let d = ValueCoinDecision { round, coin, est };
        let rstate = self.round_mut(round, undo.as_deref_mut());
        let prev_decision = rstate.decision.replace(d);
        if let Some(u) = undo.as_deref_mut() {
            u.ops
                .push(ValueRunUndoOp::DecisionPrev(round, prev_decision));
        }
        let mut step = Transition {
            changed: true,
            value_decision: Some(d),
            ..Transition::default()
        };
        if self.init(next, est, &mut step, undo.as_deref_mut()) {
            self.join(next, est, &mut step, undo)?;
        }
        Ok(step)
    }

    /// Install authenticated votes (including our own) in any order. No
    /// rule runs until all votes, valid values and decisions are installed.
    pub fn from_stored_messages<'v>(
        view: impl Into<Arc<TrustView>>,
        messages: &[(ValidatorId, MessageBody)],
        valid_values: impl IntoIterator<Item = &'v Value>,
        binary_coins: &[(u32, CoinDecision)],
        value_coins: &[ValueCoinDecision],
    ) -> Result<(Self, Vec<MessageBody>), Error> {
        let mut store = Recovery::new(view.into());
        store.load_valid_values(valid_values);
        for (sender, body) in messages {
            store.load(*sender, body.clone())?;
        }
        for &(round, d) in binary_coins {
            store.questions.entry(round).or_default().coins.push(d);
        }
        for &d in value_coins {
            store.load_coin(d)?;
        }
        store.resume()
    }

    // Peer mail and even valid values can be missing. The earliest own CONT
    // containing est suffices: a lower-ranked member persists in every superset.
    fn validate_coin(&self, d: ValueCoinDecision) -> Result<(), Error> {
        let chain = self.rounds[&d.round]
            .conts_by_sender
            .get(&self.view.owner)
            .ok_or(Error::InconsistentLog)?;
        let rank = d.est.rank(&d.coin);
        chain
            .values()
            .find(|c| c.binary_search(&d.est).is_ok())
            .filter(|c| c.iter().all(|v| v.rank(&d.coin) >= rank))
            .map(|_| ())
            .ok_or(Error::InconsistentLog)
    }

    // In increasing round order, an INIT sent by step 6 is already in
    // the vote table when the next round checks for confirmation.
    fn resume_round(&mut self, round: u32, step: &mut Transition) -> Result<(), Error> {
        if let Some(question) = self.questions.get_mut(&round) {
            step.sent.extend(
                question
                    .resume_sends()
                    .into_iter()
                    .map(|m| m.into_body(round)),
            );
            self.check_result();
            if self.result.is_some() {
                return Ok(());
            }
        }
        let state = self.rounds.get_mut(&round).unwrap();
        for (&value, ids) in &mut state.inits {
            if self.view.has_weak_support(ids) && ids.insert(self.view.owner) {
                step.sent.push(ValueInit { round, value });
            }
            if self.view.has_strong_support(ids) {
                state.values.insert(value);
            }
        }
        if state.values.is_empty()
            && state.elects.is_empty()
            && state.finishes.is_empty()
            && state.conts.is_empty()
            && !self.questions.contains_key(&round)
        {
            return Ok(());
        }
        self.evaluate(round, step, None)?;
        if self.result.is_none() {
            if let Some(&d) = self.decision(round) {
                self.init(round + 1, d.est, step, None);
                let lower: Vec<_> = self.rounds[&round]
                    .values
                    .iter()
                    .copied()
                    .filter(|&value| d.passes_on(value))
                    .collect();
                for value in lower {
                    self.init(round + 1, value, step, None);
                }
            }
        }
        Ok(())
    }
}

impl ValueCoinDecision {
    fn passes_on(&self, value: Value) -> bool {
        value.rank(&self.coin) < self.est.rank(&self.coin)
    }
}

// Temporary vote tables for a single recovery. COB-8 owns all binary
// validation, including conflicting votes, estimates and held future mail.
#[derive(Default)]
struct StoredQuestion {
    votes: BTreeSet<(ValidatorId, BinaryMessage)>,
    coins: Vec<CoinDecision>,
}

impl StoredQuestion {
    fn recover(self, view: &Arc<TrustView>, state: &Round) -> Result<BinaryRun, Error> {
        // Only own INITs survive reliably. With both bits on disk one
        // was a relay. Prefer yes for our own FINISH, otherwise no if
        // we signed a CONT. Peer mail cannot disambiguate an unordered log.
        let own = [false, true].map(|bit| {
            self.votes
                .contains(&(view.owner, BinaryMessage::Init { round: 0, bit }))
        });
        let votes: Vec<_> = self.votes.into_iter().collect();
        let restore = |input| BinaryRun::restore(view.clone(), &votes, input, &self.coins);
        match own {
            [false, false] => restore(None),
            [true, false] if state.last_cont_sent.is_none() => Err(Error::InconsistentLog),
            [true, false] => restore(Some(false)),
            [false, true] => restore(Some(true)),
            [true, true] if state.last_cont_sent.is_none() => restore(Some(true)),
            [true, true] => {
                let prefer_yes = state.finishes.contains_key(&view.owner);
                restore(Some(prefer_yes)).or_else(|_| restore(Some(!prefer_yes)))
            }
        }
    }
}

pub(super) struct Recovery {
    run: ValueRun,
    questions: BTreeMap<u32, StoredQuestion>,
}

impl Recovery {
    pub(super) fn new(view: Arc<TrustView>) -> Self {
        Self {
            run: ValueRun::new(view),
            questions: BTreeMap::new(),
        }
    }

    fn load_valid_values<'v>(&mut self, values: impl IntoIterator<Item = &'v Value>) {
        self.run.rounds.entry(0).or_default().values.extend(values);
    }

    pub(super) fn load(&mut self, sender: ValidatorId, body: MessageBody) -> Result<bool, Error> {
        if sender != self.run.view.owner && !self.run.view.trusts(sender) {
            return Err(Error::InconsistentLog);
        }
        if matches!(body.type_code(), 6..=9) {
            return Ok(self.run.record_value(sender, body, None)?.1);
        }
        let (round, vote) = BinaryMessage::from_body(&body)?;
        Ok(self
            .questions
            .entry(round)
            .or_default()
            .votes
            .insert((sender, vote)))
    }

    fn load_binary_coin(&mut self, round: u32, d: CoinDecision) {
        self.questions.entry(round).or_default().coins.push(d);
    }

    fn load_coin(&mut self, d: ValueCoinDecision) -> Result<(), Error> {
        let next = d.round.checked_add(1).ok_or(Error::InconsistentLog)?;
        let state = self.run.rounds.entry(d.round).or_default();
        if state.decision.replace(d).is_some() {
            return Err(Error::InconsistentLog);
        }
        self.run.rounds.entry(next).or_default();
        Ok(())
    }

    fn resume(self) -> Result<(ValueRun, Vec<MessageBody>), Error> {
        let mut run = self.run;
        let mut step = Transition::default();
        for (round, stored) in self.questions {
            let state = run.rounds.entry(round).or_default();
            let question = stored.recover(&run.view, state)?;
            run.questions.insert(round, question);
        }
        for state in run.rounds.values_mut() {
            // COB-10 restart rule: `values` starts with every value named by
            // our own signed ELECT and CONT messages of this round.
            if let Some(&value) = state.elects.get(&run.view.owner) {
                if let Some(last) = &state.last_cont_sent {
                    if last.binary_search(&value).is_err() {
                        return Err(Error::InconsistentLog);
                    }
                }
                state.values.insert(value);
            }
            if let Some(last) = &state.last_cont_sent {
                state.values.extend(last.iter().copied());
            }
            for (&value, ids) in &state.inits {
                if run.view.has_strong_support(ids) {
                    state.values.insert(value);
                }
            }
        }
        for d in run.rounds.values().filter_map(|state| state.decision) {
            run.validate_coin(d)?;
        }
        run.check_result();
        for round in run.rounds.keys().copied().collect::<Vec<_>>() {
            if run.result.is_some() {
                break;
            }
            run.resume_round(round, &mut step)?;
        }
        // COB-19 (3). A complete proof can decide before any live relay.
        // Only the questions in its prefix and the winning FINISH are due.
        if let Some((value, deciding)) = run.result {
            for (&round, question) in run.questions.range_mut(..=deciding) {
                step.sent.extend(
                    question
                        .resume_sends()
                        .into_iter()
                        .map(|m| m.into_body(round)),
                );
            }
            run.rounds.get_mut(&deciding).unwrap().finish(
                run.view.owner,
                deciding,
                value,
                &mut step,
                None,
            );
        }
        for (&round, state) in &run.rounds {
            if !state.values.is_empty() {
                run.current = round;
                run.joined += state.values.len();
            }
        }
        Ok((run, step.sent))
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ValueEngineSnapshot {
    pub(super) runs: BTreeMap<u64, ValueRun>,
    pub(super) stored_messages: Vec<Vec<u8>>,
    pub(super) stored_valid_values: BTreeMap<u64, BTreeSet<Value>>,
    pub(super) stored_binary_coins: Vec<(u64, u32, CoinDecision)>,
    pub(super) stored_value_coins: Vec<(u64, ValueCoinDecision)>,
}

/// One COB-10 run per slot. The caller provides the fixed view, keys,
/// delivery, COB-14 validity and both kinds of coin. Persist all additions
/// to the four stores in one transaction before dispatching any sends.
#[derive(Clone)]
pub struct ValueEngine<'a> {
    view: Arc<TrustView>,
    signer: &'a SignatureKeyPair,
    keys: Keyring,
    runs: BTreeMap<u64, ValueRun>,
    stored_messages: Vec<Vec<u8>>,
    stored_valid_values: BTreeMap<u64, BTreeSet<Value>>,
    stored_binary_coins: Vec<(u64, u32, CoinDecision)>,
    stored_value_coins: Vec<(u64, ValueCoinDecision)>,
    #[cfg(test)]
    pub(super) staged_clones: usize,
}

struct ValueApplyGuard<'a, 'b> {
    engine: &'b mut ValueEngine<'a>,
    undo: Option<ValueEngineUndo>,
}

impl Drop for ValueApplyGuard<'_, '_> {
    fn drop(&mut self) {
        if let Some(undo) = self.undo.take() {
            undo.rollback(self.engine);
        }
    }
}

impl<'a> ValueEngine<'a> {
    pub fn new(
        view: impl Into<Arc<TrustView>>,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
    ) -> Result<Self, Error> {
        let view = view.into();
        let keys = keyring(view.owner, signer, known_keys)?;
        Ok(Self::with_keys(view, signer, keys))
    }

    pub(super) fn with_keys(
        view: Arc<TrustView>,
        signer: &'a SignatureKeyPair,
        keys: Keyring,
    ) -> Self {
        Self {
            view,
            signer,
            keys,
            runs: BTreeMap::new(),
            stored_messages: Vec::new(),
            stored_valid_values: BTreeMap::new(),
            stored_binary_coins: Vec::new(),
            stored_value_coins: Vec::new(),
            #[cfg(test)]
            staged_clones: 0,
        }
    }

    pub(super) fn take_stored_messages(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.stored_messages)
    }

    pub fn run(&self, slot: u64) -> Option<&ValueRun> {
        self.runs.get(&slot)
    }

    #[cfg(test)]
    pub(super) fn has_binary_question(&self, slot: u64, round: u32) -> bool {
        self.runs
            .get(&slot)
            .is_some_and(|run| run.questions.contains_key(&round))
    }

    #[cfg(test)]
    pub(super) fn test_snapshot(&self) -> ValueEngineSnapshot {
        let Self {
            view: _,
            signer: _,
            keys: _,
            runs,
            stored_messages,
            stored_valid_values,
            stored_binary_coins,
            stored_value_coins,
            staged_clones: _,
        } = self;
        ValueEngineSnapshot {
            runs: runs.clone(),
            stored_messages: stored_messages.clone(),
            stored_valid_values: stored_valid_values.clone(),
            stored_binary_coins: stored_binary_coins.clone(),
            stored_value_coins: stored_value_coins.clone(),
        }
    }

    pub fn result(&self, slot: u64) -> Option<(Value, u32)> {
        self.run(slot)?.result()
    }

    pub fn awaiting_binary_coins(&self, slot: u64) -> Vec<(u32, u32)> {
        self.run(slot)
            .map(ValueRun::awaiting_binary_coins)
            .unwrap_or_default()
    }

    pub fn awaiting_value_coins(&self, slot: u64) -> Vec<u32> {
        self.run(slot)
            .map(ValueRun::awaiting_value_coins)
            .unwrap_or_default()
    }

    pub fn stored_messages(&self) -> &[Vec<u8>] {
        &self.stored_messages
    }

    pub fn stored_valid_values(&self) -> &BTreeMap<u64, BTreeSet<Value>> {
        &self.stored_valid_values
    }

    pub fn stored_binary_coins(&self) -> &[(u64, u32, CoinDecision)] {
        &self.stored_binary_coins
    }

    pub fn stored_value_coins(&self) -> &[(u64, ValueCoinDecision)] {
        &self.stored_value_coins
    }

    /// Authenticate even duplicates and local sends. Keep the first signed
    /// bytes for each vote verbatim, regardless of signature randomness.
    pub fn from_stored_messages(
        view: impl Into<Arc<TrustView>>,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored_frames: &[Vec<u8>],
        stored_valid_values: &BTreeMap<u64, BTreeSet<Value>>,
        stored_binary_coins: &[(u64, u32, CoinDecision)],
        stored_value_coins: &[(u64, ValueCoinDecision)],
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let mut engine = Self::new(view, signer, known_keys)?;
        let mut slots = BTreeMap::new();
        let new_slot = || Recovery::new(engine.view.clone());
        for (&slot, values) in stored_valid_values {
            if slot == 0 {
                return Err(Error::WrongSlot);
            }
            let store = slots.entry(slot).or_insert_with(new_slot);
            store.load_valid_values(values);
        }
        for frame in stored_frames {
            let parsed = ParsedFrame::parse_run(frame, &|_| false)?;
            let sender = parsed.message.sender;
            if sender != engine.view.owner && !engine.view.trusts(sender) {
                return Err(Error::InconsistentLog);
            }
            let msg = engine.verify(parsed)?;
            let store = slots.entry(msg.slot).or_insert_with(new_slot);
            if store.load(sender, msg.body)? {
                engine.stored_messages.push(frame.clone());
            }
        }
        for &(slot, round, d) in stored_binary_coins {
            let store = slots.get_mut(&slot).ok_or(Error::InconsistentLog)?;
            store.load_binary_coin(round, d);
        }
        for &(slot, d) in stored_value_coins {
            slots
                .get_mut(&slot)
                .ok_or(Error::InconsistentLog)?
                .load_coin(d)?;
        }
        let mut out = Vec::new();
        for (slot, store) in slots {
            out.extend(engine.resume_slot(slot, store)?);
        }
        engine
            .stored_messages
            .extend(out.iter().map(|o| o.frame.clone()));
        engine.stored_valid_values.clone_from(stored_valid_values);
        for (&slot, run) in &engine.runs {
            if !run.valid_values().is_empty() {
                engine
                    .stored_valid_values
                    .entry(slot)
                    .or_default()
                    .extend(run.valid_values().iter().copied());
            }
        }
        engine
            .stored_binary_coins
            .extend_from_slice(stored_binary_coins);
        engine
            .stored_value_coins
            .extend_from_slice(stored_value_coins);
        Ok((engine, out))
    }

    fn resume_slot(&mut self, slot: u64, store: Recovery) -> Result<Vec<Outbound>, Error> {
        let (run, due) = store.resume()?;
        let out = due
            .into_iter()
            .map(|body| self.sign(slot, body))
            .collect::<Result<_, _>>()?;
        self.runs.insert(slot, run);
        Ok(out)
    }

    pub(super) fn restore_slot(
        &mut self,
        slot: u64,
        mut store: Recovery,
        valid: &BTreeSet<Value>,
        binary: &[(u32, CoinDecision)],
        value: &[ValueCoinDecision],
    ) -> Result<Vec<Outbound>, Error> {
        store.load_valid_values(valid);
        for &(round, d) in binary {
            store.load_binary_coin(round, d);
        }
        for &d in value {
            store.load_coin(d)?;
        }
        let out = self.resume_slot(slot, store)?;
        let restored_valid = self.runs[&slot].valid_values().clone();
        if !restored_valid.is_empty() {
            self.stored_valid_values.insert(slot, restored_valid);
        }
        self.stored_binary_coins
            .extend(binary.iter().map(|&(r, d)| (slot, r, d)));
        self.stored_value_coins
            .extend(value.iter().map(|&d| (slot, d)));
        self.stored_messages
            .extend(out.iter().map(|o| o.frame.clone()));
        Ok(out)
    }

    fn sign(&self, slot: u64, body: MessageBody) -> Result<Outbound, Error> {
        Self::sign_with(&self.view, self.signer, slot, body)
    }

    fn sign_with(
        view: &TrustView,
        signer: &SignatureKeyPair,
        slot: u64,
        body: MessageBody,
    ) -> Result<Outbound, Error> {
        let message = Message {
            chain: view.chain.clone(),
            sender: view.owner,
            slot,
            body,
        };
        Ok(Outbound {
            recipient: None,
            frame: message.encode(Some(signer))?,
        })
    }

    // Mutate the run and persistent logs with a Drop-guarded ValueEngineUndo
    // covering the entire apply path. Both Err and caught panics roll back.
    fn apply_undo(
        &mut self,
        slot: u64,
        received: Option<&[u8]>,
        valid: Option<Value>,
        change: impl FnOnce(&mut ValueRun, &mut ValueRunUndo) -> Result<Transition, Error>,
    ) -> Result<(Vec<Outbound>, Option<ValueEngineUndo>), Error> {
        if slot == 0 {
            return Err(Error::WrongSlot);
        }
        let stored_messages_len = self.stored_messages.len();
        let binary_coins_len = self.stored_binary_coins.len();
        let value_coins_len = self.stored_value_coins.len();
        let run_created = !self.runs.contains_key(&slot);
        if run_created {
            self.runs.insert(slot, ValueRun::new(self.view.clone()));
        } else {
            #[cfg(test)]
            {
                self.staged_clones += 1;
            }
        }
        let run_undo = ValueRunUndo::new(self.runs.get(&slot).unwrap());
        let mut guard = ValueApplyGuard {
            engine: self,
            undo: Some(ValueEngineUndo {
                slot,
                run_created,
                run_undo,
                added_valid: None,
                binary_coins_len,
                value_coins_len,
                stored_messages_len,
            }),
        };
        let step = {
            let run = guard.engine.runs.get_mut(&slot).unwrap();
            let undo = &mut guard.undo.as_mut().unwrap().run_undo;
            change(run, undo)?
        };
        if !step.changed {
            return Ok((Vec::new(), None));
        }
        let out = step
            .sent
            .into_iter()
            .map(|body| Self::sign_with(&guard.engine.view, guard.engine.signer, slot, body))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(frame) = received {
            guard.engine.stored_messages.push(frame.to_vec());
        }
        if let Some((round, d)) = step.binary_decision {
            guard.engine.stored_binary_coins.push((slot, round, d));
        }
        if let Some(d) = step.value_decision {
            guard.engine.stored_value_coins.push((slot, d));
        }
        let added_valid = valid.and_then(|value| {
            let created_set = !guard.engine.stored_valid_values.contains_key(&slot);
            let inserted = guard
                .engine
                .stored_valid_values
                .entry(slot)
                .or_default()
                .insert(value);
            inserted.then_some((slot, value, created_set))
        });
        guard.undo.as_mut().unwrap().added_valid = added_valid;
        guard
            .engine
            .stored_messages
            .extend(out.iter().map(|o| o.frame.clone()));
        let undo = guard.undo.take().expect("value engine undo active");
        Ok((out, Some(undo)))
    }

    pub fn add_valid_value(&mut self, slot: u64, value: Value) -> Result<Vec<Outbound>, Error> {
        Ok(self.add_valid_value_undo(slot, value)?.0)
    }

    pub(super) fn add_valid_value_undo(
        &mut self,
        slot: u64,
        value: Value,
    ) -> Result<(Vec<Outbound>, Option<ValueEngineUndo>), Error> {
        if slot == 0 {
            return Err(Error::WrongSlot);
        }
        if self
            .runs
            .get(&slot)
            .is_some_and(|run| run.result().is_some() || run.valid_values().contains(&value))
        {
            return Ok((Vec::new(), None));
        }
        self.apply_undo(slot, None, Some(value), |run, u| {
            run.add_valid_value_undo(value, Some(u))
        })
    }

    pub fn supply_binary_coin(
        &mut self,
        slot: u64,
        cob10_round: u32,
        binary_round: u32,
        coin: bool,
    ) -> Result<Vec<Outbound>, Error> {
        Ok(self
            .supply_binary_coin_undo(slot, cob10_round, binary_round, coin)?
            .0)
    }

    pub(super) fn supply_binary_coin_undo(
        &mut self,
        slot: u64,
        cob10_round: u32,
        binary_round: u32,
        coin: bool,
    ) -> Result<(Vec<Outbound>, Option<ValueEngineUndo>), Error> {
        if slot == 0 {
            return Err(Error::WrongSlot);
        }
        if self
            .runs
            .get(&slot)
            .is_none_or(|run| run.result().is_some())
        {
            return Err(Error::UnexpectedCoin);
        }
        self.apply_undo(slot, None, None, |run, u| {
            run.supply_binary_coin_undo(cob10_round, binary_round, coin, Some(u))
        })
    }

    pub fn supply_value_coin(
        &mut self,
        slot: u64,
        round: u32,
        coin: [u8; 48],
    ) -> Result<Vec<Outbound>, Error> {
        Ok(self.supply_value_coin_undo(slot, round, coin)?.0)
    }

    pub(super) fn supply_value_coin_undo(
        &mut self,
        slot: u64,
        round: u32,
        coin: [u8; 48],
    ) -> Result<(Vec<Outbound>, Option<ValueEngineUndo>), Error> {
        if slot == 0 {
            return Err(Error::WrongSlot);
        }
        if self
            .runs
            .get(&slot)
            .is_none_or(|run| run.result().is_some())
        {
            return Err(Error::UnexpectedCoin);
        }
        self.apply_undo(slot, None, None, |run, u| {
            run.supply_value_coin_undo(round, coin, Some(u))
        })
    }

    fn verify(&self, parsed: ParsedFrame<'_>) -> Result<Message, Error> {
        let msg = &parsed.message;
        if msg.chain != self.view.chain {
            return Err(Error::WrongChain);
        }
        let kind = msg.body.type_code();
        if !matches!(kind, 6..=13) {
            return Err(Error::UnsupportedType(kind));
        }
        let key = self.keys.get(&msg.sender).ok_or(Error::WrongSigner)?;
        parsed.verify(key.as_ref())?;
        Ok(parsed.message)
    }

    pub fn receive(&mut self, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        let parsed = ParsedFrame::parse_run(frame, &|_| false)?;
        let sender = parsed.message.sender;
        if sender == self.view.owner || !self.view.trusts(sender) {
            return Ok(Vec::new());
        }
        let msg = self.verify(parsed)?;
        Ok(self.authenticated_undo(msg, frame)?.0)
    }

    pub(super) fn authenticated_undo(
        &mut self,
        msg: Message,
        frame: &[u8],
    ) -> Result<(Vec<Outbound>, Option<ValueEngineUndo>), Error> {
        let sender = msg.sender;
        if let Some(run) = self.runs.get(&msg.slot) {
            if run.would_ignore(sender, &msg.body)? {
                return Ok((Vec::new(), None));
            }
        }
        self.apply_undo(msg.slot, Some(frame), None, |run, u| {
            run.receive_undo(sender, msg.body, Some(u))
        })
    }
}

#[cfg(test)]
#[test]
fn value_engine_apply_rolls_back_on_caught_panic_and_next_question_skips_false_rounds() {
    use super::tests::{six, uniform};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let mut engine = ValueEngine::new(uniform(0), &six().keys[0], &six().public).unwrap();
    let v = Value {
        amendment_digest: super::wire::Digest([7; 48]),
        time: 15_000,
    };
    let before = engine.runs.clone();
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = engine.apply_undo(1, None, Some(v), |run, undo| {
            let _ = run.add_valid_value_undo(v, Some(undo))?;
            panic!("simulated panic in value apply_undo");
        });
    }));
    assert!(res.is_err());
    assert_eq!(engine.runs, before);
    assert!(engine.stored_messages.is_empty());

    // Add valid value cleanly, then panic during an update to the existing run!
    engine.add_valid_value(1, v).unwrap();
    let before_existing = engine.runs.clone();
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = engine.apply_undo(1, None, None, |run, undo| {
            let _ = run.receive_undo(
                six().ids[1],
                MessageBody::ValueFinish { round: 0, value: v },
                Some(undo),
            )?;
            panic!("simulated panic updating existing value run");
        });
    }));
    assert!(res.is_err());
    assert_eq!(engine.runs, before_existing);

    // Verify next_question cursor skips earlier false rounds and picks the first true round.
    let mut run = ValueRun::new(uniform(0));
    run.add_valid_value(v).unwrap();
    for r in 0..3u32 {
        for peer in 1..=5 {
            run.receive(
                six().ids[peer],
                MessageBody::BinaryFinish {
                    cob10_round: r,
                    round: 0,
                    bit: false,
                },
            )
            .unwrap();
        }
    }
    assert_eq!(run.next_question, 3);
    assert_eq!(run.result(), None);
    for peer in 1..=5 {
        run.receive(
            six().ids[peer],
            MessageBody::ValueFinish { round: 3, value: v },
        )
        .unwrap();
        run.receive(
            six().ids[peer],
            MessageBody::BinaryFinish {
                cob10_round: 3,
                round: 0,
                bit: true,
            },
        )
        .unwrap();
    }
    assert_eq!(run.result(), Some((v, 3)));
}
