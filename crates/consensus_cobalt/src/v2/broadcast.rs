//! COB-6 and COB-7. A run has one fixed view. Local sends are delivered to
//! the run immediately. Support counts the local ID only in subsets containing it.

use std::collections::{btree_map::Entry, BTreeMap, BTreeSet};
use std::sync::Arc;

use postfiat_crypto_provider::{SignatureKeyPair, SignatureScheme};

use super::view::Validators;
use super::wire::{
    Amendment, AmendmentBody, CheckCoinKey, Digest, Error, Message, MessageBody, ParsedFrame,
    PublicKey, TrustView, ValidatorId,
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
    pub accepted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BroadcastRun<V> {
    view: Arc<TrustView>,
    proposer: ValidatorId,
    proposed: Option<V>,
    inits: BTreeSet<V>,
    support: BTreeSet<V>,
    echoes: BTreeMap<ValidatorId, V>,
    readies: BTreeMap<ValidatorId, V>,
    accepted: Option<V>,
}

fn record<V>(votes: &mut BTreeMap<ValidatorId, V>, sender: ValidatorId, value: V) -> bool {
    // Appendix A, COB-20. Even a conflicting second vote cannot replace the first.
    if let Entry::Vacant(entry) = votes.entry(sender) {
        entry.insert(value);
        true
    } else {
        false
    }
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
            inits: BTreeSet::new(),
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
    pub fn echo(&self, sender: ValidatorId) -> Option<&V> {
        self.echoes.get(&sender)
    }
    pub fn ready(&self, sender: ValidatorId) -> Option<&V> {
        self.readies.get(&sender)
    }
    pub fn supports(&self, value: &V) -> bool {
        self.support.contains(value)
    }

    /// Replay ordered inputs, including local choices. A send and its local
    /// delivery are the result of a transition and require no further input.
    pub fn from_stored_messages(
        view: impl Into<Arc<TrustView>>,
        proposer: ValidatorId,
        inputs: &[(Action, V)],
    ) -> Result<Self, Error> {
        let mut run = Self::new(view, proposer);
        for (action, value) in inputs {
            run.apply(*action, value.clone())?;
        }
        Ok(run)
    }

    /// Only the input value can gain support. Each output has that same value.
    pub fn apply(&mut self, action: Action, value: V) -> Result<Transition, Error> {
        use Action::*;
        let me = self.self_id();
        let mut result = Transition::default();
        if self.accepted.is_some() {
            return Ok(result);
        }
        let listens = |id| id != me && self.view.trusts(id);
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
                self.proposed = Some(value.clone());
                result.sent.push(Init(me));
                if self.view.trusts(me) {
                    self.inits.insert(value.clone());
                }
                true
            }
            Support => self.support.insert(value.clone()),
            Init(sender) => {
                sender == self.proposer && listens(sender) && self.inits.insert(value.clone())
            }
            Echo(sender) => listens(sender) && record(&mut self.echoes, sender, value.clone()),
            Ready(sender) => listens(sender) && record(&mut self.readies, sender, value.clone()),
        };
        if !result.changed {
            return Ok(result);
        }

        // COB-7 (1, 2). No phase switch: an earlier rule can become due
        // after a later one. Include the local ECHO before evaluating (3).
        let mut echoes = senders(&self.echoes, &value);
        if self.supports(&value)
            && !self.echoes.contains_key(&me)
            && (self.inits.contains(&value) || self.view.has_weak_support(&echoes))
        {
            self.echoes.insert(me, value.clone());
            echoes.insert(me);
            result.sent.push(Echo(me));
        }

        // COB-7 (3, 4). Neither rule needs the operator's support.
        let mut readies = senders(&self.readies, &value);
        if !self.readies.contains_key(&me)
            && (self.view.has_strong_support(&echoes) || self.view.has_weak_support(&readies))
        {
            self.readies.insert(me, value.clone());
            readies.insert(me);
            result.sent.push(Ready(me));
        }

        // COB-7 (5).
        if self.view.has_strong_support(&readies) {
            self.accepted = Some(value);
            result.accepted = true;
        }
        Ok(result)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum RunKeyMode {
    /// One Broadcast.lean run with potentially conflicting values.
    PerProposerSlot,
    /// Slots.lean Ballot, the COB-12 interpretation.
    PerBallot,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ballot {
    pub proposer: ValidatorId,
    pub slot: u64,
    pub amendment_digest: Digest,
}

enum Runs {
    PerProposerSlot(BTreeMap<(ValidatorId, u64), BroadcastRun<Digest>>),
    PerBallot(BTreeMap<Ballot, BroadcastRun<()>>),
}

impl Runs {
    fn apply(
        &mut self,
        view: &Arc<TrustView>,
        b: Ballot,
        action: Action,
    ) -> Result<Transition, Error> {
        match self {
            Self::PerProposerSlot(runs) => runs
                .entry((b.proposer, b.slot))
                .or_insert_with(|| BroadcastRun::new(view.clone(), b.proposer))
                .apply(action, b.amendment_digest),
            Self::PerBallot(runs) => runs
                .entry(b)
                .or_insert_with(|| BroadcastRun::new(view.clone(), b.proposer))
                .apply(action, ()),
        }
    }

    fn for_amendment(&self, slot: u64, amendment_digest: Digest) -> Vec<Ballot> {
        match self {
            Self::PerProposerSlot(runs) => runs
                .keys()
                .filter(|(_, s)| *s == slot)
                .map(|&(proposer, _)| Ballot {
                    proposer,
                    slot,
                    amendment_digest,
                })
                .collect(),
            Self::PerBallot(runs) => runs
                .keys()
                .filter(|b| b.slot == slot && b.amendment_digest == amendment_digest)
                .copied()
                .collect(),
        }
    }

    fn accepted(&self, b: Ballot) -> bool {
        match self {
            Self::PerProposerSlot(runs) => runs
                .get(&(b.proposer, b.slot))
                .is_some_and(|run| run.accepted() == Some(&b.amendment_digest)),
            Self::PerBallot(runs) => runs.get(&b).is_some_and(|run| run.accepted().is_some()),
        }
    }
}

/// None means send the same bytes to all listeners. A request or response
/// has one recipient. The caller handles routing, including unsigned requests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outbound {
    pub recipient: Option<ValidatorId>,
    pub frame: Vec<u8>,
}

/// Ordered journal for a fixed configuration. Operator decisions are local
/// inputs and cannot be recovered from wire bytes alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoredMessage {
    /// Canonical amendment bytes for the operator's yes.
    Support(Vec<u8>),
    Received(Vec<u8>),
    Sent(Outbound),
}

/// The caller must store the journal additions before distributing any
/// returned frames. No key material other than public keys goes in the log.
pub struct BroadcastEngine<'a> {
    view: Arc<TrustView>,
    signer: &'a SignatureKeyPair,
    check: CheckCoinKey<'a>,
    runs: Runs,
    keys: BTreeMap<ValidatorId, Box<PublicKey>>,
    pending: BTreeMap<ValidatorId, Vec<Vec<u8>>>,
    amendments: BTreeMap<Digest, Amendment>,
    requested: BTreeSet<(Digest, u64)>,
    supported: BTreeSet<Digest>,
    log: Vec<StoredMessage>,
}

impl<'a> BroadcastEngine<'a> {
    pub fn new(
        view: TrustView,
        mode: RunKeyMode,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        check: CheckCoinKey<'a>,
    ) -> Result<Self, Error> {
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
        let runs = match mode {
            RunKeyMode::PerProposerSlot => Runs::PerProposerSlot(BTreeMap::new()),
            RunKeyMode::PerBallot => Runs::PerBallot(BTreeMap::new()),
        };
        Ok(Self {
            view: Arc::new(view),
            signer,
            check,
            runs,
            keys,
            pending: BTreeMap::new(),
            amendments: BTreeMap::new(),
            requested: BTreeSet::new(),
            supported: BTreeSet::new(),
            log: Vec::new(),
        })
    }

    pub fn stored_messages(&self) -> &[StoredMessage] {
        &self.log
    }
    pub fn accepted(&self, b: Ballot) -> bool {
        self.runs.accepted(b)
    }
    pub fn amendment(&self, digest: Digest) -> Option<&Amendment> {
        self.amendments.get(&digest)
    }

    /// Reconstruct with the same initial view, keys and mode. Compare every
    /// regenerated send with the stored bytes. A prefix can end between an
    /// input and any of its sends. Return just the missing suffix for storage
    /// and dispatch. Already stored sends can be retransmitted verbatim.
    pub fn from_stored_messages(
        view: TrustView,
        mode: RunKeyMode,
        signer: &'a SignatureKeyPair,
        known_keys: &[PublicKey],
        check: CheckCoinKey<'a>,
        log: &[StoredMessage],
    ) -> Result<(Self, Vec<Outbound>), Error> {
        let mut engine = Self::new(view, mode, signer, known_keys, check)?;
        while engine.log.len() < log.len() {
            let start = engine.log.len();
            match &log[start] {
                StoredMessage::Support(a) => {
                    engine.support(Amendment::decode(a, check)?)?;
                }
                StoredMessage::Received(bytes) => {
                    engine.receive(bytes)?;
                }
                StoredMessage::Sent(out) => {
                    // An INIT is the only independent local send.
                    let message = Message::decode(&out.frame, Some(&signer.public_key), check)?;
                    let MessageBody::Init(a) = message.body else {
                        return Err(Error::InconsistentLog);
                    };
                    engine.propose(a)?;
                }
            }
            let end = engine.log.len().min(log.len());
            if end == start || engine.log[start..end] != log[start..end] {
                return Err(Error::InconsistentLog);
            }
        }
        let missing = engine.log[log.len()..]
            .iter()
            .map(|entry| {
                if let StoredMessage::Sent(out) = entry {
                    Ok(out.clone())
                } else {
                    Err(Error::InconsistentLog)
                }
            })
            .collect::<Result<_, _>>()?;
        Ok((engine, missing))
    }

    fn outgoing(
        &self,
        recipient: Option<ValidatorId>,
        slot: u64,
        body: MessageBody,
    ) -> Result<Outbound, Error> {
        let signer = body.is_signed().then_some(self.signer);
        let msg = Message {
            chain: self.view.chain.clone(),
            sender: self.view.owner,
            slot,
            body,
        };
        Ok(Outbound {
            recipient,
            frame: msg.encode(signer)?,
        })
    }

    fn store_sends(&mut self, output: &[Outbound]) {
        self.log
            .extend(output.iter().cloned().map(StoredMessage::Sent));
    }

    fn check_amendment(&self, a: &Amendment) -> Result<Digest, Error> {
        if a.chain != self.view.chain {
            return Err(Error::WrongChain);
        }
        // Local inputs must pass the same check as received and replayed bytes.
        if let AmendmentBody::RemoveCoinKey { key, .. } = &a.body {
            if !(self.check)(key.as_bytes()) {
                return Err(Error::InvalidKey);
            }
        }
        a.digest()
    }

    fn remember(&mut self, digest: Digest, a: Amendment) {
        self.requested.remove(&(digest, a.slot));
        self.amendments.insert(digest, a);
    }

    pub fn propose(&mut self, a: Amendment) -> Result<Vec<Outbound>, Error> {
        let amendment_digest = self.check_amendment(&a)?;
        let b = Ballot {
            proposer: self.view.owner,
            slot: a.slot,
            amendment_digest,
        };
        let mut out = Vec::new();
        self.advance(b, Action::Propose, Some(&a), &mut out)?;
        if !out.is_empty() {
            self.remember(amendment_digest, a);
            self.store_sends(&out);
        }
        Ok(out)
    }

    /// An operator decision for exactly this amendment, across proposers.
    /// The caller determines eligibility for support outside COB-7.
    pub fn support(&mut self, a: Amendment) -> Result<Vec<Outbound>, Error> {
        let digest = self.check_amendment(&a)?;
        if !self.supported.insert(digest) {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for b in self.runs.for_amendment(a.slot, digest) {
            self.advance(b, Action::Support, None, &mut out)?;
        }
        self.log.push(StoredMessage::Support(a.encode()?));
        self.remember(digest, a);
        self.store_sends(&out);
        Ok(out)
    }

    fn advance(
        &mut self,
        b: Ballot,
        action: Action,
        proposal: Option<&Amendment>,
        out: &mut Vec<Outbound>,
    ) -> Result<bool, Error> {
        let Ballot {
            proposer,
            slot,
            amendment_digest,
        } = b;
        // Install a prior yes for a newly encountered ballot. Existing runs
        // already acted on it in support().
        if action != Action::Support
            && self.supported.contains(&amendment_digest)
            && self
                .amendments
                .get(&amendment_digest)
                .is_some_and(|a| a.slot == slot)
        {
            self.runs.apply(&self.view, b, Action::Support)?;
        }
        let transition = self.runs.apply(&self.view, b, action)?;
        for sent in transition.sent {
            let body = match sent {
                Action::Init(_) => {
                    MessageBody::Init(proposal.ok_or(Error::InconsistentLog)?.clone())
                }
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
            out.push(self.outgoing(None, slot, body)?);
        }
        Ok(transition.changed)
    }

    pub fn receive(&mut self, frame: &[u8]) -> Result<Vec<Outbound>, Error> {
        let parsed = ParsedFrame::parse(frame, self.check)?;
        if parsed.message.chain != self.view.chain {
            return Err(Error::WrongChain);
        }
        let sender = parsed.message.sender;
        match &parsed.message.body {
            MessageBody::Init(_)
            | MessageBody::Echo { .. }
            | MessageBody::Ready { .. }
            | MessageBody::Amendment(_)
                if sender == self.view.owner || !self.view.trusts(sender) =>
            {
                return Ok(Vec::new());
            }
            MessageBody::GetAmendment(digest)
                if sender == self.view.owner || !self.amendments.contains_key(digest) =>
            {
                return Ok(Vec::new());
            }
            _ => {}
        }

        let mut out = Vec::new();
        let changed = if !parsed.message.body.is_signed() {
            self.key_message(parsed.message, &mut out)?
        } else if let Some(key) = self.keys.get(&sender) {
            parsed.verify(key.as_ref())?;
            self.authenticated(parsed.message, &mut out)?
        } else {
            // The frame is inert until its sender's key arrives. In particular
            // it has not consumed that sender's ECHO or READY allowance.
            let waiting = self.pending.entry(sender).or_default();
            if waiting.iter().any(|old| old == frame) {
                return Ok(out);
            }
            waiting.push(frame.to_vec());
            if waiting.len() == 1 {
                out.push(self.outgoing(Some(sender), 0, MessageBody::GetKey(sender))?);
            }
            true
        };
        if changed {
            self.log.push(StoredMessage::Received(frame.to_vec()));
            self.store_sends(&out);
        }
        Ok(out)
    }

    fn key_message(&mut self, msg: Message, out: &mut Vec<Outbound>) -> Result<bool, Error> {
        match msg.body {
            MessageBody::GetKey(id) => {
                let Some(key) = self.keys.get(&id) else {
                    return Ok(false);
                };
                out.push(self.outgoing(Some(msg.sender), 0, MessageBody::Key(key.clone()))?);
            }
            MessageBody::Key(key) => {
                // Any holder may reply. Bind the bytes to the requested ID,
                // never to the unauthenticated sender in the header.
                let id = ValidatorId::from_public_key(key.as_ref())?;
                let waiting = self.pending.remove(&id).ok_or(Error::InvalidKey)?;
                self.keys.insert(id, key.clone());
                for bytes in waiting {
                    if let Ok(verified) = Message::decode(&bytes, Some(key.as_ref()), self.check) {
                        match self.authenticated(verified, out) {
                            // A bad reply cannot suppress other queued messages.
                            Err(Error::WrongAmendment) | Ok(_) => {}
                            Err(err) => return Err(err),
                        }
                    }
                }
            }
            _ => return Err(Error::WrongSigner),
        }
        Ok(true)
    }

    fn authenticated(&mut self, msg: Message, out: &mut Vec<Outbound>) -> Result<bool, Error> {
        let sender = msg.sender;
        let slot = msg.slot;
        match msg.body {
            MessageBody::Init(a) => {
                let amendment_digest = a.digest()?;
                let b = Ballot {
                    proposer: sender,
                    slot,
                    amendment_digest,
                };
                let changed = self.advance(b, Action::Init(sender), None, out)?
                    || !self.amendments.contains_key(&amendment_digest);
                self.remember(amendment_digest, a);
                Ok(changed)
            }
            MessageBody::Echo {
                proposer,
                amendment_digest,
            }
            | MessageBody::Ready {
                proposer,
                amendment_digest,
            } => {
                let action = if matches!(msg.body, MessageBody::Echo { .. }) {
                    Action::Echo(sender)
                } else {
                    Action::Ready(sender)
                };
                let b = Ballot {
                    proposer,
                    slot,
                    amendment_digest,
                };
                let changed = self.advance(b, action, None, out)?;
                if changed && !self.amendments.contains_key(&amendment_digest) {
                    self.requested.insert((amendment_digest, slot));
                    out.push(self.outgoing(
                        Some(sender),
                        0,
                        MessageBody::GetAmendment(amendment_digest),
                    )?);
                }
                Ok(changed)
            }
            MessageBody::GetAmendment(digest) => {
                let Some(a) = self.amendments.get(&digest) else {
                    return Ok(false);
                };
                out.push(self.outgoing(Some(sender), 0, MessageBody::Amendment(a.clone()))?);
                Ok(true)
            }
            MessageBody::Amendment(a) => {
                let digest = a.digest()?;
                if self.amendments.contains_key(&digest) {
                    return Ok(false);
                }
                if !self.requested.contains(&(digest, a.slot)) {
                    return Err(Error::WrongAmendment);
                }
                self.remember(digest, a);
                Ok(true)
            }
            _ => Err(Error::WrongSigner),
        }
    }
}
