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
fn proves(body: &MessageBody, winner: Value, r: u32) -> bool {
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
        self.state.pruned_checks_through = stored.pruned_checks_through;
        self.state.last_pruned_check = stored.last_pruned_check;
        self.state.last_check_t = stored.last_pruned_check;
        Ok(())
    }

    /// On connection and at the COB-5 retry interval while waiting. Include
    /// every installed view still in use for the open slot or later slots.
    pub fn get_messages_request(&self) -> Result<Vec<u8>, Error> {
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
        peers.remove(&self.owner());
        self.request(GetMessages {
            first_slot,
            first_time,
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

    pub(super) fn receive_sync(&mut self, parsed: ParsedFrame<'_>) -> Result<Vec<Outbound>, Error> {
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
        let Some(key) = self.keys.get(&sender) else {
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
            } => {
                let mut out = Vec::new();
                for frame in &self.frames {
                    let m = ParsedFrame::parse_run(frame, self.check)?.message;
                    if m.sender != self.owner() && senders.binary_search(&m.sender).is_err() {
                        continue;
                    }
                    let include = match m.body {
                        Check { time, .. } => time >= first_time,
                        _ => matches!(m.body.type_code(), 1..=3 | 5..=13) && m.slot >= first_slot,
                    };
                    if include {
                        out.push(Outbound {
                            recipient: Some(sender),
                            frame: frame.clone(),
                        });
                    }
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

    fn proof_vote(&self, msg: &Message, value: Value, round: u32) -> bool {
        (msg.sender == self.owner() || self.listens(msg)) && proves(&msg.body, value, round)
    }

    pub fn slot_proof(&self, slot: u64) -> Option<SlotProof> {
        let value = *self.ratified().get(&slot)?;
        let (_, round) = self.value_run(slot)?.result()?;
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
        if snapshot
            .listed_amendments
            .iter()
            .all(|(k, v)| self.ratified().get(k) == Some(v))
        {
            snapshot.pruned_checks_through = Some(z);
        }
        let mut finished = BTreeMap::new();
        for &k in snapshot.listed_amendments.keys() {
            if !self.active(k) {
                let result = self
                    .value_run(k)
                    .and_then(|run| run.result())
                    .ok_or(Error::InconsistentLog)?;
                finished.insert(k, result);
                snapshot.stored_coins.remove(&k);
            }
        }
        if finished.is_empty() && snapshot.pruned_checks_through.is_none() {
            return Ok(());
        }
        // Retain the text if a pruned CHECK was its only reference.
        let mut referenced = BTreeSet::new();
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
                }
                Amendment(a) => {
                    fetched.push((snapshot.stored_frames.len(), a.slot, a.digest()?));
                    snapshot.stored_frames.push(frame);
                }
                _ => {
                    if let Some(&(value, round)) = finished.get(&msg.slot) {
                        if let Init(a) = &msg.body {
                            if a.digest()? == value.amendment_digest {
                                snapshot
                                    .retained_texts
                                    .insert(value.amendment_digest, a.clone());
                            }
                        }
                        if !self.proof_vote(&msg, value, round) {
                            continue;
                        }
                    } else if msg.sender != self.owner() {
                        referenced.extend(
                            super::references(&msg)
                                .into_iter()
                                .filter(|(_, d)| self.state.texts.contains_key(d)),
                        );
                    }
                    snapshot.stored_frames.push(frame);
                }
            }
        }
        for (index, k, d) in fetched {
            if finished.contains_key(&k) || !referenced.contains(&(k, d)) {
                if finished
                    .get(&k)
                    .is_none_or(|(winner, _)| winner.amendment_digest == d)
                {
                    snapshot
                        .retained_texts
                        .insert(d, self.state.texts[&d].as_ref().clone());
                }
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
