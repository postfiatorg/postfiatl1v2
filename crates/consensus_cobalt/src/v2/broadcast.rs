//! COB-6 and COB-7. A run has one fixed view. Local sends are delivered to
//! the run immediately. Support counts the local ID only in subsets containing it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use postfiat_crypto_provider::SignatureKeyPair;

use super::view::Validators;
use super::wire::{
    keyring, Amendment, AmendmentBody, CheckCoinKey, Digest, Error, Keyring, Message, MessageBody,
    ParsedFrame, PublicKey, TrustView, ValidatorId,
};

/// External choices and authenticated deliveries of Broadcast.lean. Only
/// Init, Echo and Ready can be sent. Acceptance is local state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Propose,
    Support,
    Init(ValidatorId),
    Echo(ValidatorId),
    Ready(ValidatorId),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Transition {
    pub changed: bool,
    pub sent: Vec<Action>,
    /// True only for the first acceptance in this run.
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BroadcastRun<V> {
    view: Arc<TrustView>,
    proposer: ValidatorId,
    proposed: Option<V>,
    init: Option<V>,
    support: BTreeSet<V>,
    echoes: BTreeMap<ValidatorId, V>,
    readies: BTreeMap<ValidatorId, V>,
    accepted: Option<V>,
}

fn senders<V: Eq>(votes: &BTreeMap<ValidatorId, V>, value: &V) -> Validators {
    votes
        .iter()
        .filter_map(|(&sender, v)| (v == value).then_some(sender))
        .collect()
}

impl<V: Clone + Ord> BroadcastRun<V> {
    pub fn new(view: impl Into<Arc<TrustView>>, proposer: ValidatorId) -> Self {
        Self {
            view: view.into(),
            proposer,
            proposed: None,
            init: None,
            support: BTreeSet::new(),
            echoes: BTreeMap::new(),
            readies: BTreeMap::new(),
            accepted: None,
        }
    }

    pub fn self_id(&self) -> ValidatorId {
        self.view.owner
    }
    pub fn accepted(&self) -> Option<&V> {
        self.accepted.as_ref()
    }
    pub fn init(&self) -> Option<&V> {
        self.init.as_ref()
    }
    pub fn echo(&self, sender: ValidatorId) -> Option<&V> {
        self.echoes.get(&sender)
    }
    pub fn ready(&self, sender: ValidatorId) -> Option<&V> {
        self.readies.get(&sender)
    }
    pub fn supports(&self, value: &V) -> bool {
        self.support.contains(value)
    }

    /// Load authenticated sends and deliveries in any order, then return
    /// only the newly due sends, each paired with its value.
    pub fn from_stored_messages(
        view: impl Into<Arc<TrustView>>,
        proposer: ValidatorId,
        messages: &[(Action, V)],
        supported_values: &[V],
    ) -> Result<(Self, Vec<(Action, V)>), Error> {
        let mut run = Self::new(view, proposer);
        let mut values = BTreeSet::new();
        for (action, value) in messages {
            run.record_message(*action, value)?;
            values.insert(value);
        }
        run.support.extend(supported_values.iter().cloned());
        let mut sent = Vec::new();
        for value in values {
            let mut result = Transition::default();
            run.evaluate(value, &mut result);
            sent.extend(result.sent.into_iter().map(|a| (a, value.clone())));
        }
        Ok((run, sent))
    }

    /// A live peer's conflicting second message is ignored. A store with
    /// both versions cannot determine which was counted and is inconsistent.
    fn record_message(&mut self, action: Action, value: &V) -> Result<bool, Error> {
        use Action::*;
        let me = self.self_id();
        let (sender, previous) = match action {
            Init(id) if id == self.proposer => (id, self.proposed.as_ref().or(self.init())),
            Echo(id) => (id, self.echo(id)),
            Ready(id) => (id, self.ready(id)),
            _ => return Err(Error::InconsistentLog),
        };
        if sender != me && !self.view.trusts(sender) {
            return Err(Error::InconsistentLog);
        }
        if let Some(old) = previous {
            return if old == value {
                Ok(false)
            } else {
                Err(Error::InconsistentLog)
            };
        }
        match action {
            Init(_) => self.record_init(value),
            Echo(_) => {
                self.echoes.insert(sender, value.clone());
            }
            Ready(_) => {
                self.readies.insert(sender, value.clone());
            }
            _ => unreachable!(),
        }
        Ok(true)
    }

    fn record_init(&mut self, value: &V) {
        if self.proposer == self.self_id() {
            self.proposed = Some(value.clone());
        }
        if self.view.trusts(self.proposer) {
            self.init = Some(value.clone());
        }
    }

    /// Only the input value can gain support. Each output has that same value.
    pub fn apply(&mut self, action: Action, value: V) -> Result<Transition, Error> {
        use Action::*;
        let me = self.self_id();
        let mut result = Transition::default();
        result.changed = match action {
            Propose => {
                if me != self.proposer {
                    return Err(Error::WrongSigner);
                }
                if let Some(old) = &self.proposed {
                    return if *old == value {
                        Ok(result)
                    } else {
                        Err(Error::ConflictingProposal)
                    };
                }
                self.record_init(&value);
                result.sent.push(Init(me));
                true
            }
            Support => self.support.insert(value.clone()),
            Init(sender) | Echo(sender) | Ready(sender) => {
                // COB-1 and COB-20. Only the first trusted delivery counts.
                sender != me && matches!(self.record_message(action, &value), Ok(true))
            }
        };
        if result.changed {
            self.evaluate(&value, &mut result);
        }
        Ok(result)
    }

    fn evaluate(&mut self, value: &V, result: &mut Transition) {
        let me = self.self_id();
        // COB-7 (1, 2). Even after acceptance, a late INIT or operator
        // decision can enable ECHO. Count our ECHO before evaluating (3).
        let mut echoes = senders(&self.echoes, value);
        if self.supports(value)
            && !self.echoes.contains_key(&me)
            && (self.init() == Some(value) || self.view.has_weak_support(&echoes))
        {
            self.echoes.insert(me, value.clone());
            echoes.insert(me);
            result.sent.push(Action::Echo(me));
        }

        // COB-7 (3, 4). Neither rule needs the operator's support.
        let mut readies = senders(&self.readies, value);
        if !self.readies.contains_key(&me)
            && (self.view.has_strong_support(&echoes) || self.view.has_weak_support(&readies))
        {
            self.readies.insert(me, value.clone());
            readies.insert(me);
            result.sent.push(Action::Ready(me));
        }

        // COB-7 (5).
        if self.accepted.is_none() && self.view.has_strong_support(&readies) {
            self.accepted = Some(value.clone());
            result.accepted = true;
        }
    }
}

/// COB-12 and Slots.lean. Every proposer and amendment pair has its own run.
#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ballot {
    pub proposer: ValidatorId,
    pub slot: u64,
    pub amendment_digest: Digest,
}

impl Ballot {
    pub(super) fn from_message(msg: &Message) -> Result<(Self, Action), Error> {
        let sender = msg.sender;
        let (proposer, amendment_digest, action) = match &msg.body {
            MessageBody::Init(a) => (sender, a.digest()?, Action::Init(sender)),
            MessageBody::Echo {
                proposer,
                amendment_digest,
            } => (*proposer, *amendment_digest, Action::Echo(sender)),
            MessageBody::Ready {
                proposer,
                amendment_digest,
            } => (*proposer, *amendment_digest, Action::Ready(sender)),
            _ => return Err(Error::InconsistentLog),
        };
        Ok((
            Self {
                proposer,
                slot: msg.slot,
                amendment_digest,
            },
            action,
        ))
    }
}

/// None means send the same bytes to all listeners. A request or response
/// has one recipient. The caller handles routing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outbound {
    pub recipient: Option<ValidatorId>,
    pub frame: Vec<u8>,
}

/// Persist new signed broadcast frames and accepted signed AMENDMENT frames
/// before dispatch. Operator decisions stay separate from the wire frames.
#[derive(Clone)]
pub struct BroadcastEngine<'a> {
    view: Arc<TrustView>,
    signer: &'a SignatureKeyPair,
    check: CheckCoinKey<'a>,
    runs: BTreeMap<Ballot, BroadcastRun<()>>,
    keys: Keyring,
    amendments: BTreeMap<Digest, Amendment>,
    requested: BTreeMap<Digest, BTreeSet<u64>>,
    supported_amendments: BTreeSet<Digest>,
    stored_messages: Vec<Vec<u8>>,
}

impl<'a> BroadcastEngine<'a> {
    pub fn new(
        view: TrustView,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        check: CheckCoinKey<'a>,
    ) -> Result<Self, Error> {
        let keys = keyring(view.owner, signer, known_keys)?;
        Ok(Self::with_keys(Arc::new(view), signer, keys, check))
    }

    pub(super) fn with_keys(
        view: Arc<TrustView>,
        signer: &'a SignatureKeyPair,
        keys: Keyring,
        check: CheckCoinKey<'a>,
    ) -> Self {
        Self {
            view,
            signer,
            check,
            runs: BTreeMap::new(),
            keys,
            amendments: BTreeMap::new(),
            requested: BTreeMap::new(),
            supported_amendments: BTreeSet::new(),
            stored_messages: Vec::new(),
        }
    }

    pub(super) fn take_stored_messages(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.stored_messages)
    }

    pub fn stored_messages(&self) -> &[Vec<u8>] {
        &self.stored_messages
    }

    #[cfg(test)]
    pub(super) fn requested_slots(&self, digest: Digest) -> Option<&BTreeSet<u64>> {
        self.requested.get(&digest)
    }

    pub fn supported_amendments(&self) -> impl Iterator<Item = &Amendment> {
        self.supported_amendments
            .iter()
            .map(|d| &self.amendments[d])
    }

    pub fn accepted(&self, b: Ballot) -> bool {
        self.runs
            .get(&b)
            .is_some_and(|run| run.accepted().is_some())
    }

    // COB-7 counts votes within one proposer, slot and digest.
    // ECHO needs weak ECHO or weak READY support; READY needs strong ECHO
    // or weak READY support (COB-7 steps 3 and 4).
    pub(super) fn has_echo_support(&self, ballot: Ballot) -> bool {
        self.runs.get(&ballot).is_some_and(|run| {
            run.accepted().is_some()
                || self.view.has_weak_support(&senders(&run.echoes, &()))
                || self.view.has_weak_support(&senders(&run.readies, &()))
        })
    }

    pub(super) fn has_ready_support(&self, ballot: Ballot) -> bool {
        self.runs.get(&ballot).is_some_and(|run| {
            run.accepted().is_some()
                || self.view.has_strong_support(&senders(&run.echoes, &()))
                || self.view.has_weak_support(&senders(&run.readies, &()))
        })
    }

    #[cfg(test)]
    pub(super) fn run_count(&self) -> usize {
        self.runs.len()
    }

    pub(super) fn accepted_digest(&self, digest: Digest) -> bool {
        self.runs
            .iter()
            .any(|(b, run)| b.amendment_digest == digest && run.accepted().is_some())
    }

    pub fn amendment(&self, digest: Digest) -> Option<&Amendment> {
        self.amendments.get(&digest)
    }

    /// Recover a set of signed messages, including our own sends and fetched
    /// signed AMENDMENT frames. Verify and install every frame before
    /// evaluating any rule. A stored signature is retained verbatim even when
    /// another signature covers the same vote. Any digest still missing its
    /// amendment text is requested again from the trusted peers that named it.
    pub fn from_stored_messages(
        view: TrustView,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        stored_frames: &[Vec<u8>],
        supported_amendments: &[Amendment],
        check: CheckCoinKey<'a>,
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let mut engine = Self::new(view, signer, known_keys, check)?;
        let mut kept: Vec<Option<Vec<u8>>> = vec![None; stored_frames.len()];
        let mut fetched_amendments: Vec<(usize, Digest, Amendment, Vec<u8>)> = Vec::new();
        let mut referenced_slots: BTreeMap<Digest, BTreeSet<u64>> = BTreeMap::new();
        let mut peer_slots: BTreeMap<Digest, BTreeSet<u64>> = BTreeMap::new();
        let mut peer_senders: BTreeMap<Digest, BTreeSet<ValidatorId>> = BTreeMap::new();

        for (index, frame) in stored_frames.iter().enumerate() {
            let parsed = ParsedFrame::parse_run(frame, check)?;
            let sender = parsed.message.sender;
            if sender != engine.view.owner && !engine.view.trusts(sender) {
                return Err(Error::InconsistentLog);
            }
            let msg = engine.verify(parsed)?;
            if let MessageBody::Amendment(a) = msg.body {
                if sender == engine.view.owner {
                    return Err(Error::InconsistentLog);
                }
                let digest = engine.check_amendment(&a)?;
                fetched_amendments.push((index, digest, a, frame.clone()));
                continue;
            }
            let (b, action) = Ballot::from_message(&msg)?;
            let run = engine
                .runs
                .entry(b)
                .or_insert_with(|| BroadcastRun::new(engine.view.clone(), b.proposer));
            if run.record_message(action, &())? {
                kept[index] = Some(frame.clone());
                referenced_slots
                    .entry(b.amendment_digest)
                    .or_default()
                    .insert(b.slot);
                if let MessageBody::Init(a) = msg.body {
                    engine.remember(b.amendment_digest, a);
                } else if sender != engine.view.owner {
                    peer_slots
                        .entry(b.amendment_digest)
                        .or_default()
                        .insert(b.slot);
                    peer_senders
                        .entry(b.amendment_digest)
                        .or_default()
                        .insert(sender);
                }
            }
        }

        let mut stored_amendment_frames = BTreeSet::new();
        for (index, digest, a, frame) in fetched_amendments {
            if !referenced_slots
                .get(&digest)
                .is_some_and(|slots| slots.contains(&a.slot))
            {
                return Err(Error::InconsistentLog);
            }
            engine.remember(digest, a);
            if stored_amendment_frames.insert(digest) {
                kept[index] = Some(frame);
            }
        }
        engine.stored_messages = kept.into_iter().flatten().collect();

        for a in supported_amendments {
            let digest = engine.check_amendment(a)?;
            engine.supported_amendments.insert(digest);
            engine.remember(digest, a.clone());
        }

        let mut due = Vec::new();
        for (&b, run) in &mut engine.runs {
            if engine
                .amendments
                .get(&b.amendment_digest)
                .is_some_and(|a| a.slot != b.slot)
            {
                // Peer votes and our READY may predate the text. Retain the
                // signed evidence without acting on a now-invalid slot. Our
                // ECHO, however, requires a local yes for that exact slot.
                if run.echo(engine.view.owner).is_some() {
                    return Err(Error::InconsistentLog);
                }
                continue;
            }
            if engine.supported_amendments.contains(&b.amendment_digest) {
                run.support.insert(());
            }
            let mut result = Transition::default();
            run.evaluate(&(), &mut result);
            due.extend(result.sent.into_iter().map(|action| (b, action)));
        }
        let mut out = Vec::new();
        for (b, action) in due {
            let send = engine.broadcast(b, action, None)?;
            engine.stored_messages.push(send.frame.clone());
            out.push(send);
        }
        for (digest, peers) in peer_senders {
            if !engine.amendments.contains_key(&digest) {
                if let Some(slots) = peer_slots.get(&digest) {
                    engine
                        .requested
                        .entry(digest)
                        .or_default()
                        .extend(slots.iter().copied());
                }
                for peer in peers {
                    out.push(engine.outgoing(Some(peer), 0, MessageBody::GetAmendment(digest))?);
                }
            }
        }
        Ok((engine, out))
    }

    fn outgoing(
        &self,
        recipient: Option<ValidatorId>,
        slot: u64,
        body: MessageBody,
    ) -> Result<Outbound, Error> {
        let msg = Message {
            chain: self.view.chain.clone(),
            sender: self.view.owner,
            slot,
            body,
        };
        Ok(Outbound {
            recipient,
            frame: msg.encode(Some(self.signer))?,
        })
    }

    fn broadcast(
        &self,
        b: Ballot,
        action: Action,
        proposal: Option<&Amendment>,
    ) -> Result<Outbound, Error> {
        let Ballot {
            proposer,
            slot,
            amendment_digest,
        } = b;
        let body = match action {
            Action::Init(_) => MessageBody::Init(proposal.ok_or(Error::InconsistentLog)?.clone()),
            Action::Echo(_) => MessageBody::Echo {
                proposer,
                amendment_digest,
            },
            Action::Ready(_) => MessageBody::Ready {
                proposer,
                amendment_digest,
            },
            _ => return Err(Error::InconsistentLog),
        };
        self.outgoing(None, slot, body)
    }

    fn check_amendment(&self, a: &Amendment) -> Result<Digest, Error> {
        if a.chain != self.view.chain {
            return Err(Error::WrongChain);
        }
        // Local inputs must pass the same check as received and restored bytes.
        if let AmendmentBody::RemoveCoinKey { key, .. } = &a.body {
            if !(self.check)(key.as_bytes()) {
                return Err(Error::InvalidKey);
            }
        }
        a.digest()
    }

    fn remember(&mut self, digest: Digest, a: Amendment) {
        self.requested.remove(&digest);
        self.amendments.insert(digest, a);
    }

    pub fn propose(&mut self, a: Amendment) -> Result<Vec<Outbound>, Error> {
        let amendment_digest = self.check_amendment(&a)?;
        let b = Ballot {
            proposer: self.view.owner,
            slot: a.slot,
            amendment_digest,
        };
        let (run, out) = self.stage(b, Action::Propose, Some(&a))?;
        self.remember(amendment_digest, a);
        if let Some(run) = run {
            self.commit(b, run, &out);
        }
        Ok(out)
    }

    /// An operator decision for exactly this amendment, across proposers.
    /// The caller determines eligibility for support outside COB-7.
    pub fn support(&mut self, a: Amendment) -> Result<Vec<Outbound>, Error> {
        let digest = self.check_amendment(&a)?;
        if self.supported_amendments.contains(&digest) {
            return Ok(Vec::new());
        }
        let mut staged = Vec::new();
        for &b in self
            .runs
            .keys()
            .filter(|b| b.slot == a.slot && b.amendment_digest == digest)
        {
            staged.push((b, self.stage(b, Action::Support, None)?));
        }
        self.supported_amendments.insert(digest);
        self.remember(digest, a);
        let mut out = Vec::new();
        for (b, (run, sends)) in staged {
            if let Some(run) = run {
                self.commit(b, run, &sends);
            }
            out.extend(sends);
        }
        Ok(out)
    }

    // Slots owns the cross-family text cache and authenticates deliveries
    // before routing a ballot to its fixed-view engine.
    pub(super) fn restore_ballot(
        &mut self,
        b: Ballot,
        votes: &[(Action, ())],
    ) -> Result<Vec<Outbound>, Error> {
        let (run, due) =
            BroadcastRun::from_stored_messages(self.view.clone(), b.proposer, votes, &[])?;
        let out = due
            .into_iter()
            .map(|(action, ())| self.broadcast(b, action, None))
            .collect::<Result<Vec<_>, _>>()?;
        self.commit(b, run, &out);
        Ok(out)
    }

    // A withdrawal changes future ECHO eligibility. Signed votes stand.
    pub(super) fn withdraw_support_for_digest(&mut self, slot: u64, digest: Digest) {
        self.supported_amendments.remove(&digest);
        self.amendments.remove(&digest);
        for (b, run) in &mut self.runs {
            if b.slot == slot && b.amendment_digest == digest {
                run.support.remove(&());
            }
        }
    }

    pub(super) fn void_losing_support(&mut self, winner: Digest) {
        self.supported_amendments.retain(|d| *d == winner);
        self.amendments.retain(|d, _| *d == winner);
        for (b, run) in &mut self.runs {
            if b.amendment_digest != winner {
                run.support.clear();
            }
        }
    }

    pub(super) fn advance(
        &mut self,
        b: Ballot,
        action: Action,
        received: Option<&[u8]>,
    ) -> Result<Vec<Outbound>, Error> {
        let (run, out) = self.stage(b, action, None)?;
        if let Some(run) = run {
            if let Some(frame) = received {
                self.stored_messages.push(frame.to_vec());
            }
            self.commit(b, run, &out);
        }
        Ok(out)
    }

    // A transition counts our own votes immediately. Publish it only once
    // every corresponding envelope has been signed and verified.
    fn stage(
        &self,
        b: Ballot,
        action: Action,
        proposal: Option<&Amendment>,
    ) -> Result<(Option<BroadcastRun<()>>, Vec<Outbound>), Error> {
        let mut run = self.runs.get(&b).cloned().unwrap_or_else(|| {
            let mut run = BroadcastRun::new(self.view.clone(), b.proposer);
            if self.supported_amendments.contains(&b.amendment_digest) {
                run.support.insert(());
            }
            run
        });
        let transition = run.apply(action, ())?;
        let sends = transition
            .sent
            .into_iter()
            .map(|sent| self.broadcast(b, sent, proposal))
            .collect::<Result<_, _>>()?;
        Ok((transition.changed.then_some(run), sends))
    }

    fn commit(&mut self, b: Ballot, run: BroadcastRun<()>, out: &[Outbound]) {
        self.runs.insert(b, run);
        self.stored_messages
            .extend(out.iter().map(|send| send.frame.clone()));
    }

    fn verify(&self, parsed: ParsedFrame<'_>) -> Result<Message, Error> {
        if parsed.message.chain != self.view.chain {
            return Err(Error::WrongChain);
        }
        let sender = parsed.message.sender;
        let kind = parsed.message.body.type_code();
        if matches!(kind, 4..=13) {
            return Err(Error::UnsupportedType(kind));
        }
        let key = self.keys.get(&sender).ok_or(Error::WrongSigner)?;
        parsed.verify(key.as_ref())?;
        Ok(parsed.message)
    }

    pub fn receive(&mut self, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        let parsed = ParsedFrame::parse_run(frame, self.check)?;
        let sender = parsed.message.sender;
        if sender == self.view.owner {
            return Ok(Vec::new());
        }
        // Requests (COB-6 (4)) are answered for any validator whose signature
        // we can check, even if we do not listen to them in agreement. They
        // change no state and are not stored.
        if matches!(parsed.message.body, MessageBody::GetAmendment(_)) {
            if !self.view.trusts(sender) && !self.keys.contains_key(&sender) {
                return Ok(Vec::new());
            }
            let msg = self.verify(parsed)?;
            return self.authenticated(msg, frame);
        }
        if !self.view.trusts(sender) {
            return Ok(Vec::new());
        }
        let msg = self.verify(parsed)?;
        self.authenticated(msg, frame)
    }

    fn authenticated(&mut self, msg: Message, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        let sender = msg.sender;
        match msg.body {
            MessageBody::GetAmendment(digest) => {
                let Some(a) = self.amendments.get(&digest) else {
                    return Ok(Vec::new());
                };
                Ok(vec![self.outgoing(
                    Some(sender),
                    0,
                    MessageBody::Amendment(a.clone()),
                )?])
            }
            MessageBody::Amendment(a) => {
                let digest = a.digest()?;
                if self.amendments.contains_key(&digest) {
                    return Ok(Vec::new());
                }
                if !self
                    .requested
                    .get(&digest)
                    .is_some_and(|slots| slots.contains(&a.slot))
                {
                    return Err(Error::WrongAmendment);
                }
                self.remember(digest, a);
                self.stored_messages.push(frame.to_vec());
                Ok(Vec::new())
            }
            MessageBody::Init(_) | MessageBody::Echo { .. } | MessageBody::Ready { .. } => {
                let (b, action) = Ballot::from_message(&msg)?;
                let digest = b.amendment_digest;
                if let MessageBody::Init(a) = msg.body {
                    let out = self.advance(b, action, Some(frame))?;
                    self.remember(digest, a);
                    return Ok(out);
                }
                if self
                    .amendments
                    .get(&digest)
                    .is_some_and(|a| a.slot != b.slot)
                {
                    return Err(Error::WrongSlot);
                }
                // COB-6 (4) applies even to duplicate votes and accepted ballots.
                let request = if self.amendments.contains_key(&digest) {
                    None
                } else {
                    Some(self.outgoing(Some(sender), 0, MessageBody::GetAmendment(digest))?)
                };
                let mut out = self.advance(b, action, Some(frame))?;
                if let Some(request) = request {
                    self.requested.entry(digest).or_default().insert(b.slot);
                    out.push(request);
                }
                Ok(out)
            }
            body => Err(Error::UnsupportedType(body.type_code())),
        }
    }
}
