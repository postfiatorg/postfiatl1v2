//! COB-4, COB-5 and COB-19. Directory traffic never enters agreement logs.
//! Proofs are ordinary signed votes, checked using the receiver's own views.

use super::{SlotsEngine, StoredState, CHECK_INTERVAL_MS};
use crate::v2::broadcast::Outbound;
use crate::v2::wire::{
    DontHaveRequest, Error, Message, MessageBody, ParsedFrame, PublicKey, SignedTrustView,
    ValidatorId, Value,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use MessageBody::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotProof {
    pub slot: u64,
    pub value: Value,
    pub round: u32,
    pub frames: Vec<Vec<u8>>,
    pub keys: BTreeMap<ValidatorId, Box<PublicKey>>,
}

// Slots.Proof in Proofs.lean. The round in the binary run itself is always 0
// on FINISH. It is the COB-10 round that identifies the question.
pub(super) fn proves(body: &MessageBody, winner: Value, r: u32) -> bool {
    match body {
        Accept {
            amendment_digest,
            time,
        } => *amendment_digest == winner.amendment_digest && *time == winner.time,
        BinaryFinish {
            cob10_round, bit, ..
        } => *cob10_round <= r && *bit == (*cob10_round == r),
        ValueFinish { round, value } => *round == r && *value == winner,
        _ => false,
    }
}

pub const DEFAULT_GET_MESSAGES_PORTION_BYTES: usize = 4 * 1024 * 1024;
pub const DEFAULT_GET_MESSAGES_PORTION_FRAMES: usize = 32;

// Several rounds may share a single (sender, type) bit, and CHECKs
// have no bitmap. Remember the last sent position for repeat requests.
// This is a bounded, disposable delivery hint, never consensus state.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Position {
    Slot(u64, ValidatorId, u8, u32, usize),
    Check(u64, ValidatorId),
}
pub(super) type Pages = BTreeMap<ValidatorId, (u64, u64, Position)>;

impl SlotsEngine<'_> {
    pub fn signed_views(&self) -> &BTreeMap<ValidatorId, SignedTrustView> {
        &self.state.signed_views
    }

    pub fn known_keys(&self) -> &BTreeMap<ValidatorId, Box<PublicKey>> {
        &self.keys
    }

    pub(super) fn restore_sync(&mut self, stored: &StoredState) -> Result<(), Error> {
        let keys = Arc::make_mut(&mut self.keys);
        for (&id, pk) in &stored.known_keys {
            if ValidatorId::from_public_key(pk.as_ref())? != id {
                return Err(Error::InvalidKey);
            }
            keys.insert(id, pk.clone());
        }
        for (&id, signed) in &stored.signed_views {
            if signed.view().owner != id || signed.view().chain != self.state.views[0].chain {
                return Err(Error::InvalidView);
            }
            let key = keys.get(&id).ok_or(Error::WrongSigner)?;
            SignedTrustView::decode(&signed.encode(), key.as_ref())?;
        }
        self.state.signed_views = Arc::new(stored.signed_views.clone());
        if stored.pruned_checks_through > stored.final_block_z
            || stored.last_pruned_check > stored.pruned_checks_through
            || [stored.pruned_checks_through, stored.last_pruned_check]
                .into_iter()
                .flatten()
                .any(|t| !t.is_multiple_of(CHECK_INTERVAL_MS))
        {
            return Err(Error::InconsistentLog);
        }
        if stored.pruned_rounds.keys().ne(stored.pruned_slots.keys())
            || stored.pruned_slots.iter().any(|(k, v)| {
                stored.listed_amendments.get(k) != Some(v)
                    || stored
                        .retained_texts
                        .get(&v.amendment_digest)
                        .is_none_or(|a| a.slot != *k)
                    || stored.stored_coins.contains_key(k)
            })
        {
            return Err(Error::InconsistentLog);
        }
        self.state.pruned_slots = stored.pruned_slots.clone();
        self.state.pruned_rounds = stored.pruned_rounds.clone();
        self.state.pruned_checks_through = stored.pruned_checks_through;
        self.state.last_pruned_check = stored.last_pruned_check;
        self.state.last_check_t = stored.last_pruned_check;
        Ok(())
    }

    /// On connection and at the COB-5 retry interval while waiting. Include
    /// every installed view still in use for the open slot or later slots.
    pub fn get_messages_request(&self) -> Result<Vec<u8>, Error> {
        self.get_messages_request_for(self.owner())
    }

    pub fn get_messages_request_for(&self, peer: ValidatorId) -> Result<Vec<u8>, Error> {
        let first_slot = self.lowest_unratified_slot();
        let first_time = self.first_incomplete_time().ok_or(Error::InvalidTime)?;
        let mut peers = self.view(first_slot).trusted_list();
        for view in self
            .state
            .views
            .iter()
            .filter(|v| v.first_slot > first_slot)
        {
            peers.extend(view.trusted_list());
        }
        for k in 1..first_slot {
            if self.active(k) {
                peers.extend(self.view(k).trusted_list());
            }
        }
        peers.remove(&self.owner());
        // A set bit promises we need no more of that type from the
        // sender. Ballots, CONTs and votes in different rounds can repeat.
        // Leave them unmasked and page by position. For proofs, only mark
        // a complete sequence of binary questions and the corresponding
        // winning FINISH / ACCEPT, never a losing value's ACCEPT.
        let listed = self.state.listed_amendments.get(&first_slot);
        let mut have = BTreeMap::<ValidatorId, u16>::new();
        let mut questions = BTreeMap::<ValidatorId, BTreeSet<u32>>::new();
        let mut last = BTreeMap::new();
        let mut finishes = BTreeMap::new();
        let mut accepts = BTreeSet::new();
        for frame in &self.frames {
            let m = ParsedFrame::parse_run(frame, self.check)?.message;
            if m.slot != first_slot || m.sender == self.owner() {
                continue;
            }
            match m.body {
                BinaryFinish {
                    cob10_round, bit, ..
                } => {
                    questions.entry(m.sender).or_default().insert(cob10_round);
                    if bit {
                        last.insert(m.sender, cob10_round);
                    }
                }
                ValueFinish { round, value } => {
                    finishes.insert((m.sender, round), value);
                }
                Accept {
                    amendment_digest,
                    time,
                } => {
                    let v = Value {
                        amendment_digest,
                        time,
                    };
                    accepts.insert((m.sender, v));
                    if Some(&v) == listed {
                        *have.entry(m.sender).or_default() |= 1 << 4;
                    }
                }
                _ => {}
            }
        }
        for (id, r) in last {
            if questions[&id].range(..=r).count() as u64 == u64::from(r) + 1 {
                let mask = have.entry(id).or_default();
                *mask |= 1 << 11;
                if let Some(&v) = finishes
                    .get(&(id, r))
                    .filter(|v| listed.is_none_or(|w| w == *v))
                {
                    *mask |= 1 << 7;
                    if accepts.contains(&(id, v)) {
                        *mask |= 1 << 4;
                    }
                }
            }
        }
        let mask = |id: &ValidatorId| have.get(id).copied().unwrap_or_default();
        self.request(GetMessages {
            first_slot,
            first_time,
            first_slot_have: peers.iter().map(mask).collect(),
            responder_have: mask(&peer),
            senders: peers.into_iter().collect(),
        })
    }

    pub fn get_view_request(&self, owner: ValidatorId) -> Result<Vec<u8>, Error> {
        self.request(GetView(owner))
    }

    pub fn get_key_request(&mut self, id: ValidatorId) -> Result<Vec<u8>, Error> {
        let frame = self.request(GetKey(id))?;
        if !self.keys.contains_key(&id) {
            self.requested_keys.insert(id);
        }
        Ok(frame)
    }

    fn request(&self, body: MessageBody) -> Result<Vec<u8>, Error> {
        Message {
            chain: self.state.views[0].chain.clone(),
            sender: self.owner(),
            slot: 0,
            body,
        }
        .encode(Some(self.signer))
    }

    /// Only requests may borrow the connection key. The caller sends replies
    /// on this connection, even if another connection claims the same ID.
    pub fn receive_authenticated_request(
        &mut self,
        frame: &[u8],
        peer: ValidatorId,
        key: &PublicKey,
    ) -> Result<Vec<Outbound>, Error> {
        let parsed = ParsedFrame::parse(frame, self.check)?;
        let msg = &parsed.message;
        if !matches!(
            msg.body,
            GetView(_) | GetAmendment(_) | GetMessages { .. } | GetKey(_)
        ) {
            return Err(Error::UnsupportedType(msg.body.type_code()));
        }
        if msg.sender != peer || ValidatorId::from_public_key(key)? != peer {
            return Err(Error::WrongSigner);
        }
        self.receive_sync(parsed, Some(key))
    }

    pub(super) fn receive_sync(
        &mut self,
        parsed: ParsedFrame<'_>,
        connection: Option<&PublicKey>,
    ) -> Result<Vec<Outbound>, Error> {
        let msg = &parsed.message;
        if msg.chain != self.state.views[0].chain {
            return Err(Error::WrongChain);
        }
        let sender = msg.sender;
        if sender == self.owner() {
            return Ok(Vec::new());
        }
        // Neither the connection nor the sender field authenticates a KEY.
        // Only an ID we already need can add a key to the directory.
        match &msg.body {
            GetKey(id) => {
                let body = self.keys.get(id).map_or_else(
                    || DontHave(DontHaveRequest::GetKey(*id)),
                    |key| Key(key.clone()),
                );
                return Ok(vec![self.outgoing(Some(sender), 0, body)?]);
            }
            Key(pk) => {
                let id = ValidatorId::from_public_key(pk.as_ref())?;
                if !self.keys.contains_key(&id)
                    && (self.requested_keys.remove(&id)
                        || self.state.views.iter().any(|v| v.trusts(id)))
                {
                    Arc::make_mut(&mut self.keys).insert(id, pk.clone());
                }
                return Ok(Vec::new());
            }
            _ => {}
        }
        let Some(key) = connection.or_else(|| self.keys.get(&sender).map(AsRef::as_ref)) else {
            return Ok(Vec::new());
        };
        let owner_key = match &msg.body {
            View(v) => self.keys.get(&v.view().owner).map(|k| k.as_slice()),
            _ => None,
        };
        parsed.verify_with_view_key(key.as_ref(), owner_key)?;
        let body = match parsed.message.body {
            GetView(owner) => self.signed_views().get(&owner).map_or_else(
                || DontHave(DontHaveRequest::GetView(owner)),
                |v| View(v.clone()),
            ),
            GetAmendment(d) => self.amendment(d).map_or_else(
                || DontHave(DontHaveRequest::GetAmendment(d)),
                |a| Amendment(a.clone()),
            ),
            GetMessages {
                first_slot,
                first_time,
                senders,
                first_slot_have,
                responder_have,
            } => {
                let resume = self
                    .pages
                    .remove(&sender)
                    .filter(|(k, t, _)| (*k, *t) == (first_slot, first_time))
                    .map(|(_, _, pos)| pos);
                // Keep only a portion plus one lookahead, even for a long
                // history. Wrap if a changed bitmap hid the remaining tail.
                let mut ordered = BTreeMap::new();
                let mut earlier = BTreeMap::new();
                for (index, frame) in self.frames.iter().enumerate() {
                    let m = ParsedFrame::parse_run(frame, self.check)?.message;
                    let mask = match senders.binary_search(&m.sender) {
                        Ok(i) => first_slot_have[i],
                        Err(_) if m.sender == self.owner() => 0,
                        Err(_) => continue,
                    } | if m.sender == self.owner() {
                        responder_have
                    } else {
                        0
                    };
                    let code = m.body.type_code();
                    let pos = match m.body {
                        Check { time, .. } if time >= first_time => Position::Check(time, m.sender),
                        _ if matches!(code, 1..=3 | 5..=13) && m.slot >= first_slot => {
                            if m.slot == first_slot && mask & (1 << (code - 1)) != 0 {
                                continue;
                            }
                            if let Some((v, r)) = self.decision(m.slot) {
                                if !self.proof_vote(&m, v, r) {
                                    continue;
                                }
                                // All responders order proof votes identically,
                                // independent of when their own votes were sent.
                                let (k, kind, q) = Self::proof_key(&m);
                                // FINISH questions first, then the value FINISH
                                // and finally ACCEPT. This lets a receiver set
                                // complete proof bits even at page boundaries.
                                Position::Slot(k, m.sender, u8::MAX - kind, q, index)
                            } else {
                                Position::Slot(m.slot, m.sender, 0, 0, index)
                            }
                        }
                        _ => continue,
                    };
                    let candidates = if Some(pos) <= resume {
                        &mut earlier
                    } else {
                        &mut ordered
                    };
                    candidates.insert(pos, frame);
                    if candidates.len() > DEFAULT_GET_MESSAGES_PORTION_FRAMES + 1 {
                        candidates.pop_last();
                    }
                }
                if ordered.is_empty() {
                    ordered = earlier;
                }
                let mut out = Vec::new();
                let mut bytes = 0;
                let mut last = None;
                for (pos, frame) in ordered {
                    if out.len() == DEFAULT_GET_MESSAGES_PORTION_FRAMES
                        || (!out.is_empty()
                            && bytes + frame.len() > DEFAULT_GET_MESSAGES_PORTION_BYTES)
                    {
                        if self.pages.len() >= 1024 {
                            self.pages.pop_first();
                        }
                        self.pages
                            .insert(sender, (first_slot, first_time, last.unwrap()));
                        break;
                    }
                    last = Some(pos);
                    bytes += frame.len();
                    out.push(Outbound {
                        recipient: Some(sender),
                        frame: frame.clone(),
                    });
                }
                return Ok(out);
            }
            View(signed) => {
                let v = signed.view();
                if v.owner != self.owner()
                    && self
                        .signed_views()
                        .get(&v.owner)
                        .is_none_or(|old| v.number > old.view().number)
                {
                    Arc::make_mut(&mut self.state.signed_views).insert(v.owner, signed);
                }
                return Ok(Vec::new());
            }
            DontHave(_) => return Ok(Vec::new()),
            other => return Err(Error::UnsupportedType(other.type_code())),
        };
        Ok(vec![self.outgoing(Some(sender), 0, body)?])
    }

    pub(super) fn decision(&self, k: u64) -> Option<(Value, u32)> {
        self.state
            .pruned_slots
            .get(&k)
            .map(|&v| (v, self.state.pruned_rounds[&k]))
            .or_else(|| self.value_run(k)?.result())
    }

    // Within a winner's proof there is just one ACCEPT and one value
    // FINISH per signer, and one binary FINISH per signer per question.
    fn proof_key(msg: &Message) -> (u64, u8, u32) {
        let question = match msg.body {
            BinaryFinish { cob10_round, .. } => cob10_round,
            _ => 0,
        };
        (msg.slot, msg.body.type_code(), question)
    }

    pub(super) fn record_proof(&mut self, msg: &Message) -> bool {
        self.proof_senders
            .entry(Self::proof_key(msg))
            .or_default()
            .insert(msg.sender)
    }

    pub(super) fn late_proof(
        &mut self,
        msg: &Message,
        frame: &[u8],
    ) -> Result<Vec<Outbound>, Error> {
        if self.state.pruned_slots.contains_key(&msg.slot) {
            if !self.record_proof(msg) {
                return Ok(Vec::new());
            }
            self.frames.push(frame.to_vec());
            let mut out = Vec::new();
            self.relay_proof(Self::proof_key(msg), &mut out)?;
            return Ok(out);
        }
        // Count earlier votes against the same COB-20 cap, including
        // a sender's conflicting FINISH already in a live run.
        let slot = &self.state.slots[&msg.slot];
        let run = slot.value.run(msg.slot).ok_or(Error::InconsistentLog)?;
        let counted = match msg.body {
            Accept {
                amendment_digest,
                time,
            } => slot
                .accepts
                .get(&Value {
                    amendment_digest,
                    time,
                })
                .is_some_and(|ids| ids.contains(&msg.sender)),
            BinaryFinish { cob10_round, .. } => run
                .question(cob10_round)
                .is_some_and(|q| q.finish(msg.sender).is_some()),
            ValueFinish { round, .. } => run.has_finish(round, msg.sender),
            _ => return Err(Error::InconsistentLog),
        };
        if counted || !self.record_proof(msg) {
            return Ok(Vec::new());
        }
        self.frames.push(frame.to_vec());
        Ok(Vec::new())
    }

    pub(super) fn relay_pruned_proofs(&mut self, out: &mut Vec<Outbound>) -> Result<(), Error> {
        for key in self.proof_senders.keys().copied().collect::<Vec<_>>() {
            self.relay_proof(key, out)?;
        }
        Ok(())
    }

    fn relay_proof(&mut self, key: (u64, u8, u32), out: &mut Vec<Outbound>) -> Result<(), Error> {
        let (k, kind, question) = key;
        let owner = self.owner();
        let ids = &self.proof_senders[&key];
        if ids.contains(&owner) || !self.view(k).has_weak_support(ids) {
            return Ok(());
        }
        let (value, round) = self.decision(k).ok_or(Error::InconsistentLog)?;
        let body = match kind {
            5 => Accept {
                amendment_digest: value.amendment_digest,
                time: value.time,
            },
            8 => ValueFinish { round, value },
            12 => BinaryFinish {
                cob10_round: question,
                round: 0,
                bit: question == round,
            },
            _ => return Err(Error::InconsistentLog),
        };
        let send = self.outgoing(None, k, body)?;
        self.proof_senders.get_mut(&key).unwrap().insert(owner);
        self.frames.push(send.frame.clone());
        out.push(send);
        Ok(())
    }

    fn proof_vote(&self, msg: &Message, value: Value, round: u32) -> bool {
        (msg.sender == self.owner() || self.listens(msg)) && proves(&msg.body, value, round)
    }

    pub fn slot_proof(&self, slot: u64) -> Option<SlotProof> {
        let value = *self.ratified().get(&slot)?;
        let (_, round) = self.decision(slot)?;
        let mut frames = Vec::new();
        let mut keys = BTreeMap::new();
        for frame in &self.frames {
            let msg = ParsedFrame::parse_run(frame, self.check).ok()?.message;
            if msg.slot == slot && self.proof_vote(&msg, value, round) {
                keys.entry(msg.sender)
                    .or_insert_with(|| self.keys[&msg.sender].clone());
                frames.push(frame.clone());
            }
        }
        Some(SlotProof {
            slot,
            value,
            round,
            frames,
            keys,
        })
    }

    /// Compact in one pass over the log. Rebuild from the candidate snapshot
    /// before replacing live state, so no hidden vote or estimate survives a
    /// prune that would disappear on restart. Persist the resulting snapshot
    /// atomically before dispatching any further messages.
    pub fn prune_finalized(&mut self) -> Result<(), Error> {
        let Some(z) = self.state.final_block_z else {
            return Ok(());
        };
        let mut snapshot = self.stored_state();
        if self.final_matches(z) {
            snapshot.pruned_checks_through = Some(z);
        }
        for (&k, &v) in &snapshot.listed_amendments {
            if self.active(k) || snapshot.pruned_slots.contains_key(&k) {
                continue;
            }
            let Some(text) = self.amendment(v.amendment_digest).filter(|a| a.slot == k) else {
                // Keep the original envelopes until we can persist the winner.
                continue;
            };
            let (_, round) = self.decision(k).ok_or(Error::InconsistentLog)?;
            snapshot.pruned_slots.insert(k, v);
            snapshot.pruned_rounds.insert(k, round);
            snapshot
                .retained_texts
                .insert(v.amendment_digest, text.clone());
            snapshot.stored_coins.remove(&k);
            snapshot.slots_with_valid_value.remove(&k);
        }
        if snapshot.pruned_slots.is_empty() && snapshot.pruned_checks_through.is_none() {
            return Ok(());
        }
        let mut referenced = snapshot.pending.clone();
        let mut fetched = Vec::new();
        for frame in std::mem::take(&mut snapshot.stored_frames) {
            let msg = ParsedFrame::parse_run(&frame, self.check)?.message;
            match &msg.body {
                Check { time, .. }
                    if snapshot.pruned_checks_through.is_some_and(|t| *time <= t) =>
                {
                    if msg.sender == self.owner() {
                        snapshot.last_pruned_check = snapshot.last_pruned_check.max(Some(*time));
                    }
                    continue;
                }
                Amendment(a) => fetched.push((snapshot.stored_frames.len(), a.slot, a.digest()?)),
                _ => {
                    if let Some(&v) = snapshot.pruned_slots.get(&msg.slot) {
                        if !self.proof_vote(&msg, v, snapshot.pruned_rounds[&msg.slot]) {
                            continue;
                        }
                    } else {
                        referenced.extend(
                            super::references(&msg)
                                .into_iter()
                                .filter(|(_, d)| self.state.texts.contains_key(d)),
                        );
                    }
                }
            }
            snapshot.stored_frames.push(frame);
        }
        for (index, k, d) in fetched {
            if snapshot.pruned_slots.contains_key(&k) || !referenced.contains(&(k, d)) {
                snapshot.stored_frames[index].clear();
            }
        }
        snapshot.stored_frames.retain(|f| !f.is_empty());
        let (mut restored, sends) = Self::from_stored_state(
            self.genesis.as_ref().clone(),
            self.signer,
            &[],
            &snapshot,
            self.check,
        )?;
        if restored.ratified() != self.ratified()
            || restored.slot_state() != self.slot_state()
            || sends.iter().any(|send| send.recipient.is_none())
        {
            return Err(Error::InconsistentLog);
        }
        restored.requested_keys = std::mem::take(&mut self.requested_keys);
        *self = restored;
        Ok(())
    }
}
