//! COB-8 and Binary.lean. One fixed view per validator. The caller supplies
//! the coin bit independently at each validator, only after step 5.

use std::collections::{btree_map::Entry, BTreeMap};
use std::sync::Arc;

use postfiat_crypto_provider::{SignatureKeyPair, SignatureScheme};

pub use super::broadcast::Outbound;
use super::view::Validators;
use super::wire::{Error, Message, MessageBody, ParsedFrame, PublicKey, TrustView, ValidatorId};

/// A nonempty set of confirmed bits, with the Appendix A CONF encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub enum BitSet {
    Zero = 1,
    One = 2,
    Both = 3,
}

impl TryFrom<u8> for BitSet {
    type Error = Error;

    fn try_from(byte: u8) -> Result<Self, Error> {
        match byte {
            1 => Ok(Self::Zero),
            2 => Ok(Self::One),
            3 => Ok(Self::Both),
            _ => Err(Error::InvalidBitSet),
        }
    }
}

impl BitSet {
    pub fn singleton(bit: bool) -> Self {
        if bit {
            Self::One
        } else {
            Self::Zero
        }
    }

    pub fn contains(self, bit: bool) -> bool {
        Self::singleton(bit).is_subset_of(self)
    }

    pub fn is_subset_of(self, other: Self) -> bool {
        self == other || other.has_both()
    }

    pub fn single_bit(self) -> Option<bool> {
        match self {
            Self::Zero => Some(false),
            Self::One => Some(true),
            Self::Both => None,
        }
    }

    pub fn has_both(self) -> bool {
        self == Self::Both
    }
}

/// Authenticated deliveries and local sends within one run. FINISH is
/// run-wide. Only the wire representation carries its fixed zero round.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum BinaryMessage {
    Init { round: u32, bit: bool },
    Aux { round: u32, bit: bool },
    Conf { round: u32, set: BitSet },
    Finish { bit: bool },
}

use BinaryMessage::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CoinDecision {
    pub round: u32,
    pub coin: bool,
    pub est: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Transition {
    pub changed: bool,
    pub sent: Vec<BinaryMessage>,
    pub decision: Option<CoinDecision>,
}

type Votes<T> = BTreeMap<ValidatorId, T>;

// Ignore a second vote live. In an unordered store, conflicting versions
// cannot tell us which one counted.
fn record<T: Eq>(votes: &mut Votes<T>, sender: ValidatorId, vote: T) -> Result<bool, Error> {
    match votes.entry(sender) {
        Entry::Vacant(entry) => {
            entry.insert(vote);
            Ok(true)
        }
        Entry::Occupied(entry) if *entry.get() == vote => Ok(false),
        Entry::Occupied(_) => Err(Error::InconsistentLog),
    }
}

fn senders<T: Copy>(votes: &Votes<T>, matches: impl Fn(T) -> bool) -> Validators {
    votes
        .iter()
        .filter_map(|(&id, &v)| matches(v).then_some(id))
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Round {
    inits: [Validators; 2],
    aux: Votes<bool>,
    conf: Votes<BitSet>,
    values: Option<BitSet>,
    // Until entry, the vote tables enforce COB-20 only. Retain arrival
    // order so the first confirmation still triggers AUX on entry.
    buffered: Vec<(ValidatorId, BinaryMessage)>,
}

impl Round {
    fn record(&mut self, sender: ValidatorId, message: BinaryMessage) -> Result<bool, Error> {
        match message {
            Init { bit, .. } => Ok(self.inits[usize::from(bit)].insert(sender)),
            Aux { bit, .. } => record(&mut self.aux, sender, bit),
            Conf { set, .. } => record(&mut self.conf, sender, set),
            Finish { .. } => unreachable!("FINISH belongs to the run"),
        }
    }

    fn confirmed(&self, view: &TrustView) -> Option<BitSet> {
        match self
            .inits
            .each_ref()
            .map(|ids| view.has_strong_support(ids))
        {
            [false, false] => None,
            [true, false] => Some(BitSet::Zero),
            [false, true] => Some(BitSet::One),
            [true, true] => Some(BitSet::Both),
        }
    }

    fn aux_quorum(&self, view: &TrustView, set: BitSet) -> bool {
        view.has_strong_support(&senders(&self.aux, |b| set.contains(b)))
    }

    // Peer mail may be lost. Only our own earlier sends are durable.
    fn validate_sends(&self, me: ValidatorId, est: bool) -> Result<(), Error> {
        if self.inits[usize::from(!est)].contains(&me)
            && !self.inits[usize::from(est)].contains(&me)
        {
            return Err(Error::InconsistentLog);
        }
        if let Some(&set) = self.conf.get(&me) {
            if !self.aux.get(&me).is_some_and(|&bit| set.contains(bit)) {
                return Err(Error::InconsistentLog);
            }
        }
        Ok(())
    }

    fn validate_coin(&self, me: ValidatorId, d: CoinDecision) -> Result<(), Error> {
        let set = *self.conf.get(&me).ok_or(Error::InconsistentLog)?;
        // A different estimate requires singleton values at step 6, so
        // our earlier CONF must have named exactly that singleton.
        if d.est != d.coin && set != BitSet::singleton(d.est) {
            return Err(Error::InconsistentLog);
        }
        Ok(())
    }

    /// Steps 2–4 in dependency order. Each local send counts immediately
    /// in subsets containing the owner. Step 5 is checked in `Round::ready`.
    fn evaluate(&mut self, view: &TrustView, round: u32, sent: &mut Vec<BinaryMessage>) {
        let me = view.owner;
        for bit in [false, true] {
            let inits = &mut self.inits[usize::from(bit)];
            if !inits.contains(&me) && view.has_weak_support(inits) {
                inits.insert(me);
                sent.push(Init { round, bit });
            }
        }
        self.values = self.confirmed(view);
        if let Some(set) = self.values {
            if let Entry::Vacant(entry) = self.aux.entry(me) {
                // Live delivery confirms one bit first. On recovery either
                // bit is legal if both are confirmed and no AUX was stored.
                let bit = set == BitSet::One;
                entry.insert(bit);
                sent.push(Aux { round, bit });
            }
            // After a restart, the INITs that justified AUX can arrive last.
            if !self.conf.contains_key(&me)
                && set.contains(self.aux[&me])
                && self.aux_quorum(view, set)
            {
                self.conf.insert(me, set);
                sent.push(Conf { round, set });
            }
        }
    }

    fn ready(&self, view: &TrustView) -> bool {
        self.values
            .is_some_and(|values| self.conf_quorum(view, values))
    }

    fn conf_quorum(&self, view: &TrustView, values: BitSet) -> bool {
        self.conf
            .get(&view.owner)
            .is_some_and(|s| s.is_subset_of(values))
            && view.has_strong_support(&senders(&self.conf, |s| s.is_subset_of(values)))
    }
}

#[derive(Debug)]
pub(super) struct BinaryRunUndo {
    input: Option<bool>,
    current: Option<u32>,
    output: Option<bool>,
    decisions_len: usize,
    finishes: Vec<(ValidatorId, Option<bool>)>,
    rounds: Vec<(u32, Option<Round>)>,
}

struct BinaryRunGuard<'a> {
    run: &'a mut BinaryRun,
    undo: Option<BinaryRunUndo>,
}

impl Drop for BinaryRunGuard<'_> {
    fn drop(&mut self) {
        if let Some(undo) = self.undo.take() {
            undo.rollback(self.run);
        }
    }
}

struct BinaryApplyGuard<'a, 'b> {
    engine: &'b mut BinaryEngine<'a>,
    key: BinaryRunKey,
    created: bool,
    undo: Option<BinaryRunUndo>,
    stored_messages_len: usize,
    stored_coins_len: usize,
    prev_input: Option<bool>,
    committed: bool,
}

impl Drop for BinaryApplyGuard<'_, '_> {
    fn drop(&mut self) {
        if !self.committed {
            self.engine
                .stored_messages
                .truncate(self.stored_messages_len);
            self.engine.stored_coins.truncate(self.stored_coins_len);
            match self.prev_input {
                Some(bit) => {
                    self.engine.stored_inputs.insert(self.key, bit);
                }
                None => {
                    self.engine.stored_inputs.remove(&self.key);
                }
            }
            if let Some(undo) = self.undo.take() {
                if let Some(run) = self.engine.runs.get_mut(&self.key) {
                    undo.rollback(run);
                }
            }
            if self.created {
                self.engine.runs.remove(&self.key);
            }
        }
    }
}

impl BinaryRunUndo {
    pub(super) fn prev_current(&self) -> Option<u32> {
        self.current
    }

    pub(super) fn prev_output(&self) -> Option<bool> {
        self.output
    }

    pub(super) fn rollback(self, run: &mut BinaryRun) {
        run.input = self.input;
        run.current = self.current;
        run.output = self.output;
        run.decisions.truncate(self.decisions_len);
        for (id, prev) in self.finishes.into_iter().rev() {
            match prev {
                Some(bit) => {
                    run.finishes.insert(id, bit);
                }
                None => {
                    run.finishes.remove(&id);
                }
            }
        }
        for (r, prev) in self.rounds.into_iter().rev() {
            match prev {
                Some(round) => {
                    run.rounds.insert(r, round);
                }
                None => {
                    run.rounds.remove(&r);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinaryRun {
    view: Arc<TrustView>,
    input: Option<bool>,
    current: Option<u32>,
    rounds: BTreeMap<u32, Round>,
    finishes: Votes<bool>,
    decisions: Vec<CoinDecision>,
    output: Option<bool>,
}

impl BinaryRun {
    pub fn new(view: impl Into<Arc<TrustView>>) -> Self {
        Self {
            view: view.into(),
            input: None,
            current: None,
            rounds: BTreeMap::new(),
            finishes: Votes::new(),
            decisions: Vec::new(),
            output: None,
        }
    }

    pub fn current_round(&self) -> Option<u32> {
        self.current
    }

    pub fn values(&self, round: u32) -> Option<BitSet> {
        self.rounds.get(&round)?.values
    }

    pub(super) fn has_init_support(&self, round: u32, bit: bool) -> bool {
        self.rounds
            .get(&round)
            .is_some_and(|r| self.view.has_weak_support(&r.inits[usize::from(bit)]))
    }

    pub fn decisions(&self) -> &[CoinDecision] {
        &self.decisions
    }

    pub fn finish(&self, sender: ValidatorId) -> Option<bool> {
        self.finishes.get(&sender).copied()
    }

    pub fn output(&self) -> Option<bool> {
        self.output
    }

    pub fn awaiting_coin(&self) -> Option<u32> {
        self.current
            .filter(|r| self.output.is_none() && self.rounds[r].ready(&self.view))
    }

    /// Install all authenticated messages, including our own, before
    /// evaluating any rule. Only sends missing from the store are returned.
    pub fn from_stored_messages(
        view: impl Into<Arc<TrustView>>,
        messages: &[(ValidatorId, BinaryMessage)],
        input: Option<bool>,
        coins: &[CoinDecision],
    ) -> Result<(Self, Vec<BinaryMessage>), Error> {
        let mut run = Self::restore(view.into(), messages, input, coins)?;
        let sent = run.resume_sends();
        Ok((run, sent))
    }

    // COB-10 must be able to check the whole stored proof before any
    // question generates a new vote, even a FINISH relay.
    pub(super) fn restore(
        view: Arc<TrustView>,
        messages: &[(ValidatorId, BinaryMessage)],
        input: Option<bool>,
        coins: &[CoinDecision],
    ) -> Result<Self, Error> {
        let mut run = Self::new(view);
        run.input = input;
        run.decisions.extend_from_slice(coins);
        for &(sender, msg) in messages {
            run.load_message(sender, msg)?;
        }
        run.validate_stored()?;
        Ok(run)
    }

    fn load_message(&mut self, sender: ValidatorId, msg: BinaryMessage) -> Result<bool, Error> {
        let own = sender == self.view.owner;
        if !own && !self.view.trusts(sender) {
            return Err(Error::InconsistentLog);
        }
        match msg {
            Finish { bit } => record(&mut self.finishes, sender, bit),
            Init { round, .. } | Aux { round, .. } | Conf { round, .. } => {
                let future = self.input.is_none() || round as usize > self.decisions.len();
                if round == u32::MAX || (own && future) {
                    return Err(Error::InconsistentLog);
                }
                let state = self.rounds.entry(round).or_default();
                let changed = state.record(sender, msg)?;
                if changed && future {
                    state.buffered.push((sender, msg));
                }
                Ok(changed)
            }
        }
    }

    fn validate_stored(&mut self) -> Result<(), Error> {
        self.decisions.sort_unstable_by_key(|d| d.round);
        for (index, d) in self.decisions.iter().enumerate() {
            if self.input.is_none() || d.round as usize != index || d.round == u32::MAX {
                return Err(Error::InconsistentLog);
            }
        }

        self.output = [false, true].into_iter().find(|&bit| {
            self.view
                .has_strong_support(&senders(&self.finishes, |b| b == bit))
        });
        let me = self.view.owner;
        let Some(input) = self.input else {
            return Ok(());
        };
        let estimates = std::iter::once(input).chain(self.decisions.iter().map(|d| d.est));
        for (index, est) in estimates.enumerate() {
            let round = index as u32;
            let decision = self.decisions.get(index);
            if round == u32::MAX && self.output.is_none() {
                return Err(Error::InconsistentLog);
            }
            // A terminal coin skips step 7. Defer entry until after FINISH
            // relays, but still validate any own sends already on disk.
            if decision.is_none() && index > 0 {
                let entered = self.rounds.get(&round).is_some_and(|s| {
                    s.inits.iter().any(|ids| ids.contains(&me))
                        || s.aux.contains_key(&me)
                        || s.conf.contains_key(&me)
                });
                if !entered {
                    break;
                }
            }
            self.current = Some(round);
            let state = self.rounds.entry(round).or_default();
            state.values = state.confirmed(&self.view);
            state.validate_sends(me, est)?;
            if let Some(&d) = decision {
                state.validate_coin(me, d)?;
            }
        }
        Ok(())
    }

    // A stored coin never triggers step 6 again. Only weak support can
    // justify a new FINISH at recovery.
    pub(super) fn resume_sends(&mut self) -> Vec<BinaryMessage> {
        let mut sent = Vec::new();
        for bit in [false, true] {
            if self.output.is_none_or(|output| output == bit) {
                self.evaluate_finish(bit, false, &mut sent);
            }
        }
        if self.output.is_none() {
            let estimates = self
                .input
                .into_iter()
                .chain(self.decisions.iter().map(|d| d.est));
            for (index, est) in estimates.enumerate() {
                let round = index as u32;
                self.current = Some(round);
                let state = self.rounds.entry(round).or_default();
                if state.inits[usize::from(est)].insert(self.view.owner) {
                    sent.push(Init { round, bit: est });
                }
                state.evaluate(&self.view, round, &mut sent);
            }
        }
        sent
    }

    pub(super) fn would_ignore(&self, sender: ValidatorId, msg: BinaryMessage) -> bool {
        self.output.is_some_and(|bit| msg != Finish { bit })
            || match msg {
                Finish { .. } => self.finishes.contains_key(&sender),
                Init { round, bit } => self
                    .rounds
                    .get(&round)
                    .is_some_and(|r| r.inits[usize::from(bit)].contains(&sender)),
                Aux { round, .. } => self
                    .rounds
                    .get(&round)
                    .is_some_and(|r| r.aux.contains_key(&sender)),
                Conf { round, .. } => self
                    .rounds
                    .get(&round)
                    .is_some_and(|r| r.conf.contains_key(&sender)),
            }
    }

    pub fn input(&mut self, bit: bool) -> Result<Transition, Error> {
        let mut step = Transition::default();
        if let Some(old) = self.input {
            return if old == bit {
                Ok(step)
            } else {
                Err(Error::ConflictingInput)
            };
        }
        if self.output.is_some() {
            return Ok(step);
        }
        self.input = Some(bit);
        step.changed = true;
        self.enter(0, bit, &mut step.sent);
        Ok(step)
    }

    pub(super) fn input_undo(
        &mut self,
        bit: bool,
    ) -> Result<(Transition, Option<BinaryRunUndo>), Error> {
        if let Some(old) = self.input {
            return if old == bit {
                Ok((Transition::default(), None))
            } else {
                Err(Error::ConflictingInput)
            };
        }
        if self.output.is_some() {
            return Ok((Transition::default(), None));
        }
        let undo = BinaryRunUndo {
            input: self.input,
            current: self.current,
            output: self.output,
            decisions_len: self.decisions.len(),
            finishes: Vec::new(),
            rounds: vec![(0, self.rounds.get(&0).cloned())],
        };
        let mut guard = BinaryRunGuard {
            run: self,
            undo: Some(undo),
        };
        let step = guard.run.input(bit)?;
        let undo = guard.undo.take().filter(|_| step.changed);
        Ok((step, undo))
    }

    // Steps 1 and 7, COB-6 (3). No future delivery can trigger a rule
    // until the initial estimate for that round has been sent.
    fn enter(&mut self, round: u32, est: bool, sent: &mut Vec<BinaryMessage>) {
        self.current = Some(round);
        let state = self.rounds.entry(round).or_default();
        let buffered = std::mem::take(state).buffered;
        let init = Init { round, bit: est };
        state.inits[usize::from(est)].insert(self.view.owner);
        sent.push(init);
        state.evaluate(&self.view, round, sent);
        for (sender, msg) in buffered {
            state
                .record(sender, msg)
                .expect("buffer holds only first votes");
            state.evaluate(&self.view, round, sent);
        }
    }

    pub fn receive(
        &mut self,
        sender: ValidatorId,
        msg: BinaryMessage,
    ) -> Result<Transition, Error> {
        let mut step = Transition::default();
        if sender == self.view.owner || !self.view.trusts(sender) || self.would_ignore(sender, msg)
        {
            return Ok(step);
        }
        match msg {
            Finish { bit } => {
                step.changed = record(&mut self.finishes, sender, bit).unwrap_or(false);
                // COB-19 (2). A further matching signature augments the
                // proof without running the output rule a second time.
                if step.changed && self.output.is_none() {
                    self.evaluate_finish(bit, false, &mut step.sent);
                }
            }
            Init { round, .. } | Aux { round, .. } | Conf { round, .. } => {
                if round == u32::MAX {
                    return Err(Error::InvalidRound);
                }
                let state = self.rounds.entry(round).or_default();
                step.changed = state.record(sender, msg).unwrap_or(false);
                if step.changed {
                    if self.current.is_none_or(|r| round > r) {
                        state.buffered.push((sender, msg));
                    } else {
                        // COB-6 (2) includes rounds whose coin is already recorded.
                        state.evaluate(&self.view, round, &mut step.sent);
                    }
                }
            }
        }
        Ok(step)
    }

    pub(super) fn receive_undo(
        &mut self,
        sender: ValidatorId,
        msg: BinaryMessage,
    ) -> Result<(Transition, Option<BinaryRunUndo>), Error> {
        if sender == self.view.owner || !self.view.trusts(sender) || self.would_ignore(sender, msg)
        {
            return Ok((Transition::default(), None));
        }
        let undo = match msg {
            Finish { .. } => {
                let mut finishes = vec![(sender, self.finishes.get(&sender).copied())];
                let me = self.view.owner;
                if me != sender {
                    finishes.push((me, self.finishes.get(&me).copied()));
                }
                BinaryRunUndo {
                    input: self.input,
                    current: self.current,
                    output: self.output,
                    decisions_len: self.decisions.len(),
                    finishes,
                    rounds: Vec::new(),
                }
            }
            Init { round, .. } | Aux { round, .. } | Conf { round, .. } => {
                if round == u32::MAX {
                    return Err(Error::InvalidRound);
                }
                BinaryRunUndo {
                    input: self.input,
                    current: self.current,
                    output: self.output,
                    decisions_len: self.decisions.len(),
                    finishes: Vec::new(),
                    rounds: vec![(round, self.rounds.get(&round).cloned())],
                }
            }
        };
        let mut guard = BinaryRunGuard {
            run: self,
            undo: Some(undo),
        };
        let step = guard.run.receive(sender, msg)?;
        let undo = guard.undo.take().filter(|_| step.changed);
        Ok((step, undo))
    }

    // Binary.rule finish and output, including a proof with no local input.
    fn evaluate_finish(&mut self, bit: bool, from_coin: bool, sent: &mut Vec<BinaryMessage>) {
        let mut support = senders(&self.finishes, |b| b == bit);
        let me = self.view.owner;
        if (from_coin || self.view.has_weak_support(&support))
            && record(&mut self.finishes, me, bit).unwrap_or(false)
        {
            sent.push(Finish { bit });
            support.insert(me);
        }
        if self.view.has_strong_support(&support) {
            self.output = Some(bit);
        }
    }

    /// Step 6 uses the values confirmed when the coin arrives.
    pub fn supply_coin(&mut self, round: u32, coin: bool) -> Result<Transition, Error> {
        if self.awaiting_coin() != Some(round) {
            return Err(Error::UnexpectedCoin);
        }
        let values = self.values(round).ok_or(Error::UnexpectedCoin)?;
        let est = values.single_bit().unwrap_or(coin);
        self.advance(CoinDecision { round, coin, est }, values)
    }

    pub(super) fn supply_coin_undo(
        &mut self,
        round: u32,
        coin: bool,
    ) -> Result<(Transition, BinaryRunUndo), Error> {
        if self.awaiting_coin() != Some(round) {
            return Err(Error::UnexpectedCoin);
        }
        let me = self.view.owner;
        let rounds = round
            .checked_add(1)
            .map(|r| vec![(r, self.rounds.get(&r).cloned())])
            .unwrap_or_default();
        let undo = BinaryRunUndo {
            input: self.input,
            current: self.current,
            output: self.output,
            decisions_len: self.decisions.len(),
            finishes: vec![(me, self.finishes.get(&me).copied())],
            rounds,
        };
        let mut guard = BinaryRunGuard {
            run: self,
            undo: Some(undo),
        };
        let step = guard.run.supply_coin(round, coin)?;
        let undo = guard.undo.take().expect("binary coin undo active");
        Ok((step, undo))
    }

    fn advance(&mut self, d: CoinDecision, values: BitSet) -> Result<Transition, Error> {
        self.decisions.push(d);
        let mut step = Transition {
            changed: true,
            decision: Some(d),
            sent: Vec::new(),
        };
        if !values.has_both() && d.est == d.coin {
            self.evaluate_finish(d.est, true, &mut step.sent);
        }
        if self.output.is_none() {
            if d.round >= u32::MAX - 1 {
                self.decisions.pop();
                // Undo only a newly generated FINISH. A prior vote is immutable.
                if !step.sent.is_empty() {
                    self.finishes.remove(&self.view.owner);
                }
                return Err(Error::InvalidRound);
            }
            self.enter(d.round + 1, d.est, &mut step.sent);
        }
        Ok(step)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BinaryRunKey {
    pub slot: u64,
    pub cob10_round: u32,
}

impl BinaryMessage {
    pub fn into_body(self, cob10_round: u32) -> MessageBody {
        match self {
            Init { round, bit } => MessageBody::BinaryInit {
                cob10_round,
                round,
                bit,
            },
            Aux { round, bit } => MessageBody::BinaryAux {
                cob10_round,
                round,
                bit,
            },
            Conf { round, set } => MessageBody::BinaryConf {
                cob10_round,
                round,
                set,
            },
            Finish { bit } => MessageBody::BinaryFinish {
                cob10_round,
                round: 0,
                bit,
            },
        }
    }

    pub(super) fn from_body(body: &MessageBody) -> Result<(u32, Self), Error> {
        match *body {
            MessageBody::BinaryInit {
                cob10_round,
                round,
                bit,
            } => Ok((cob10_round, Init { round, bit })),
            MessageBody::BinaryAux {
                cob10_round,
                round,
                bit,
            } => Ok((cob10_round, Aux { round, bit })),
            MessageBody::BinaryConf {
                cob10_round,
                round,
                set,
            } => Ok((cob10_round, Conf { round, set })),
            MessageBody::BinaryFinish {
                cob10_round,
                round: 0,
                bit,
            } => Ok((cob10_round, Finish { bit })),
            _ => Err(Error::UnsupportedType(body.type_code())),
        }
    }
}

/// Signed COB-8 runs in one fixed view. The caller persists the new
/// messages, inputs and coin decisions in one transaction before dispatch.
/// A stored FINISH is the only record of a FINISH sent by step 6.
pub struct BinaryEngine<'a> {
    view: Arc<TrustView>,
    signer: &'a SignatureKeyPair,
    keys: BTreeMap<ValidatorId, Box<PublicKey>>,
    runs: BTreeMap<BinaryRunKey, BinaryRun>,
    stored_messages: Vec<Vec<u8>>,
    stored_inputs: BTreeMap<BinaryRunKey, bool>,
    stored_coins: Vec<(BinaryRunKey, CoinDecision)>,
}

impl<'a> BinaryEngine<'a> {
    pub fn new(
        view: impl Into<Arc<TrustView>>,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
    ) -> Result<Self, Error> {
        let view = view.into();
        if signer.scheme != SignatureScheme::MlDsa87
            || ValidatorId::from_public_key(&signer.public_key)? != view.owner
        {
            return Err(Error::WrongSigner);
        }
        if signer.private_key.len() != signer.scheme.private_key_len() {
            return Err(Error::InvalidKey);
        }
        let mut keys = BTreeMap::new();
        keys.insert(
            view.owner,
            Box::new(
                signer
                    .public_key
                    .as_slice()
                    .try_into()
                    .map_err(|_| Error::InvalidKey)?,
            ),
        );
        for key in known_keys {
            keys.insert(ValidatorId::from_public_key(key)?, Box::new(*key));
        }
        Ok(Self {
            view,
            signer,
            keys,
            runs: BTreeMap::new(),
            stored_messages: Vec::new(),
            stored_inputs: BTreeMap::new(),
            stored_coins: Vec::new(),
        })
    }

    pub fn run(&self, key: BinaryRunKey) -> Option<&BinaryRun> {
        self.runs.get(&key)
    }

    pub fn awaiting_coin(&self, key: BinaryRunKey) -> Option<u32> {
        self.run(key)?.awaiting_coin()
    }

    pub fn output(&self, key: BinaryRunKey) -> Option<bool> {
        self.run(key)?.output()
    }

    pub fn stored_messages(&self) -> &[Vec<u8>] {
        &self.stored_messages
    }

    pub fn stored_inputs(&self) -> &BTreeMap<BinaryRunKey, bool> {
        &self.stored_inputs
    }

    pub fn stored_coins(&self) -> &[(BinaryRunKey, CoinDecision)] {
        &self.stored_coins
    }

    /// Verify every stored signature, including our own. Keep the first
    /// frame for each vote verbatim, even if it was signed more than once.
    pub fn from_stored_messages(
        view: impl Into<Arc<TrustView>>,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored_frames: &[Vec<u8>],
        stored_inputs: &BTreeMap<BinaryRunKey, bool>,
        stored_coins: &[(BinaryRunKey, CoinDecision)],
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let mut engine = Self::new(view, signer, known_keys)?;
        for (&key, &bit) in stored_inputs {
            if key.slot == 0 {
                return Err(Error::WrongSlot);
            }
            let mut run = BinaryRun::new(engine.view.clone());
            run.input = Some(bit);
            engine.runs.insert(key, run);
        }
        for &(key, d) in stored_coins {
            let run = engine.runs.get_mut(&key).ok_or(Error::InconsistentLog)?;
            run.decisions.push(d);
        }
        for frame in stored_frames {
            let parsed = ParsedFrame::parse_run(frame, &|_| false)?;
            let sender = parsed.message.sender;
            if sender != engine.view.owner && !engine.view.trusts(sender) {
                return Err(Error::InconsistentLog);
            }
            let (key, vote) = engine.verify(parsed)?;
            let run = engine
                .runs
                .entry(key)
                .or_insert_with(|| BinaryRun::new(engine.view.clone()));
            if run.load_message(sender, vote)? {
                engine.stored_messages.push(frame.clone());
            }
        }
        engine.stored_inputs.clone_from(stored_inputs);
        engine.stored_coins.extend_from_slice(stored_coins);
        let mut due = Vec::new();
        for (&key, run) in &mut engine.runs {
            run.validate_stored()?;
            due.extend(run.resume_sends().into_iter().map(|msg| (key, msg)));
        }
        let mut out = Vec::new();
        for (key, msg) in due {
            let send = engine.sign(key, msg)?;
            engine.stored_messages.push(send.frame.clone());
            out.push(send);
        }
        Ok((engine, out))
    }

    pub fn input(&mut self, key: BinaryRunKey, bit: bool) -> Result<Vec<Outbound>, Error> {
        if key.slot == 0 {
            return Err(Error::WrongSlot);
        }
        self.apply(key, None, |run, slot| {
            let (step, undo) = run.input_undo(bit)?;
            *slot = undo;
            Ok(step)
        })
    }

    pub fn supply_coin(
        &mut self,
        key: BinaryRunKey,
        round: u32,
        coin: bool,
    ) -> Result<Vec<Outbound>, Error> {
        self.apply(key, None, |run, slot| {
            let (step, undo) = run.supply_coin_undo(round, coin)?;
            *slot = Some(undo);
            Ok(step)
        })
    }

    fn sign(&self, key: BinaryRunKey, msg: BinaryMessage) -> Result<Outbound, Error> {
        Self::sign_with(&self.view, self.signer, key, msg)
    }

    fn sign_with(
        view: &TrustView,
        signer: &SignatureKeyPair,
        key: BinaryRunKey,
        msg: BinaryMessage,
    ) -> Result<Outbound, Error> {
        let message = Message {
            chain: view.chain.clone(),
            sender: view.owner,
            slot: key.slot,
            body: msg.into_body(key.cob10_round),
        };
        Ok(Outbound {
            recipient: None,
            frame: message.encode(Some(signer))?,
        })
    }

    // Mutate the run and persistent logs with a Drop guard covering the entire
    // apply path. Both Err and caught panics roll back completely.
    fn apply(
        &mut self,
        key: BinaryRunKey,
        received: Option<&[u8]>,
        change: impl FnOnce(&mut BinaryRun, &mut Option<BinaryRunUndo>) -> Result<Transition, Error>,
    ) -> Result<Vec<Outbound>, Error> {
        let created = !self.runs.contains_key(&key);
        let stored_messages_len = self.stored_messages.len();
        let stored_coins_len = self.stored_coins.len();
        let prev_input = self.stored_inputs.get(&key).copied();
        if created {
            self.runs.insert(key, BinaryRun::new(self.view.clone()));
        }
        let mut guard = BinaryApplyGuard {
            engine: self,
            key,
            created,
            undo: None,
            stored_messages_len,
            stored_coins_len,
            prev_input,
            committed: false,
        };
        let step = change(guard.engine.runs.get_mut(&key).unwrap(), &mut guard.undo)?;
        if !step.changed {
            return Ok(Vec::new());
        }
        let out = step
            .sent
            .into_iter()
            .map(|msg| Self::sign_with(&guard.engine.view, guard.engine.signer, key, msg))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(frame) = received {
            guard.engine.stored_messages.push(frame.to_vec());
        }
        if let Some(d) = step.decision {
            guard.engine.stored_coins.push((key, d));
        }
        if let Some(bit) = guard.engine.runs[&key].input {
            guard.engine.stored_inputs.insert(key, bit);
        }
        guard
            .engine
            .stored_messages
            .extend(out.iter().map(|o| o.frame.clone()));
        guard.committed = true;
        Ok(out)
    }

    fn verify(&self, parsed: ParsedFrame<'_>) -> Result<(BinaryRunKey, BinaryMessage), Error> {
        let msg = &parsed.message;
        if msg.chain != self.view.chain {
            return Err(Error::WrongChain);
        }
        let (cob10_round, vote) = BinaryMessage::from_body(&msg.body)?;
        let public = self.keys.get(&msg.sender).ok_or(Error::WrongSigner)?;
        parsed.verify(public.as_ref())?;
        Ok((
            BinaryRunKey {
                slot: msg.slot,
                cob10_round,
            },
            vote,
        ))
    }

    pub fn receive(&mut self, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        let parsed = ParsedFrame::parse_run(frame, &|_| false)?;
        let sender = parsed.message.sender;
        if sender == self.view.owner || !self.view.trusts(sender) {
            return Ok(Vec::new());
        }
        let (key, vote) = self.verify(parsed)?;
        self.apply(key, Some(frame), |run, slot| {
            let (step, undo) = run.receive_undo(sender, vote)?;
            *slot = undo;
            Ok(step)
        })
    }
}

// Set up the boundary directly instead of executing four billion rounds.
#[test]
fn cob_8_last_round_can_finish_but_cannot_enter_the_reserved_round() {
    use super::tests::{six, subset, uniform, view};

    let me = six().ids[0];
    let mut run = BinaryRun::new(view(me, vec![subset(&[me], 0, 1)]));
    let round = u32::MAX - 1;
    run.enter(round, true, &mut Vec::new());
    assert_eq!(run.values(round), Some(BitSet::One));
    assert_eq!(run.awaiting_coin(), Some(round));
    let before = run.clone();
    assert_eq!(run.supply_coin(round, false), Err(Error::InvalidRound));
    assert_eq!(run, before);
    let step = run.supply_coin(round, true).unwrap();
    assert_eq!(step.sent, [Finish { bit: true }]);
    assert_eq!(run.output(), Some(true));
    assert_eq!(run.current_round(), Some(round));
    assert_eq!(
        run.decisions(),
        &[CoinDecision {
            round,
            coin: true,
            est: true
        }]
    );

    // A new FINISH without strong support must also be rolled back.
    let mut run = BinaryRun::new(uniform(0));
    run.enter(round, true, &mut Vec::new());
    for &peer in &six().ids[1..=4] {
        for msg in [
            Init { round, bit: true },
            Aux { round, bit: true },
            Conf {
                round,
                set: BitSet::One,
            },
        ] {
            run.receive(peer, msg).unwrap();
        }
    }
    let before = run.clone();
    assert_eq!(run.supply_coin(round, true), Err(Error::InvalidRound));
    assert_eq!(run, before);
}

#[test]
fn binary_engine_apply_rolls_back_on_caught_panic() {
    use super::tests::{six, uniform};
    use std::panic::{catch_unwind, AssertUnwindSafe};

    let mut engine = BinaryEngine::new(uniform(0), &six().keys[0], &six().public).unwrap();
    let key = BinaryRunKey {
        slot: 1,
        cob10_round: 0,
    };
    let before_runs = engine.runs.clone();
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = engine.apply(key, None, |run, slot| {
            let (_step, undo) = run.input_undo(true)?;
            *slot = undo;
            panic!("simulated panic creating new run");
        });
    }));
    assert!(res.is_err());
    assert_eq!(engine.runs, before_runs);
    assert!(engine.stored_messages.is_empty());

    // Also panic after mutating an already-existing run: BinaryApplyGuard rolls it back!
    engine.input(key, true).unwrap();
    let before_existing = engine.runs.clone();
    let before_msgs = engine.stored_messages.clone();
    let res = catch_unwind(AssertUnwindSafe(|| {
        let _ = engine.apply(key, None, |run, slot| {
            let (_step, undo) = run.receive_undo(
                six().ids[1],
                Init {
                    round: 0,
                    bit: true,
                },
            )?;
            *slot = undo;
            panic!("simulated panic mutating existing run");
        });
    }));
    assert!(res.is_err());
    assert_eq!(engine.runs, before_existing);
    assert_eq!(engine.stored_messages, before_msgs);
}
