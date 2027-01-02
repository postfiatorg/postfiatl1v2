//! COB-4, COB-5 and COB-19. Directory traffic never enters agreement logs.
//! Proofs are ordinary signed votes, checked using the receiver's own views.

use super::{SlotsEngine, StoredState, TrustStored, Validators, CHECK_INTERVAL_MS};
use crate::v2::broadcast::Outbound;
use crate::v2::wire::{
    check_cobalt_coin_key, CheckCoinKey, CheckedFrame, Digest, DontHaveRequest, Error, Message,
    MessageBody, ParsedFrame, PublicKey, SignedTrustView, ValidatorId, Value, MAX_MESSAGE_BYTES,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use MessageBody::*;

/// Pruning outcome of a prepared or direct `prune_finalized` transition.
/// Combined `mark_block_final_and_prune` calls may still persist `final_block_z`
/// or `listed_amendments` updates when the pruning step itself is `Unchanged`
/// or `MetadataOnly`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PruneOutcome {
    /// Pruning changed no durable state (live-only caches such as
    /// `prune_amendments_dirty` may still be cleared).
    Unchanged,
    /// Only `pruned_checks_through` advanced; `stored_frames` and active views
    /// are unchanged, so callers can persist without re-indexing the log.
    MetadataOnly,
    /// Expired `CHECK` frames were dropped in place without rebuilding the
    /// engine, reparsing retained frames, or rechecking coin shares.
    ChecksDropped,
    /// At least one slot was pruned or compaction rebuilt the engine from
    /// the compacted snapshot.
    Compacted,
}

/// Persistence action required before applying a [`PreparedMarkAndPrune`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreparedPersistence {
    /// Durable state is unchanged; skip disk commit.
    None,
    /// Only `final_x_ms` advanced while `final_block_z` and all other durable
    /// fields are unchanged; persist via `CobaltV2DiskStore::commit_final_x`.
    FinalXOnly(u64),
    /// Durable state changed; persist via `CobaltV2DiskStore::commit`.
    Commit,
}

/// Engine state fingerprint captured when preparing a mark/prune transition.
/// Checked on `full_stored_state` and `apply_prepared_mark_and_prune` so a
/// stale transition (mutated engine or post-apply reuse) cannot silently apply
/// mismatched frame indices even in release builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PreparedBaseSnapshot {
    frames_len: usize,
    log_revision: u64,
    non_tail_revision: u64,
    used_through: u64,
    final_block_z: Option<u64>,
    final_x_ms: Option<u64>,
    in_force_through: u64,
    pruned_checks_through: Option<u64>,
    last_pruned_check: Option<u64>,
}

impl PreparedBaseSnapshot {
    fn capture(engine: &SlotsEngine<'_>) -> Self {
        Self {
            frames_len: engine.frames.len(),
            log_revision: engine.log_revision,
            non_tail_revision: engine.non_tail_revision,
            used_through: engine.state.used_through,
            final_block_z: engine.state.final_block_z,
            final_x_ms: engine.state.final_x_ms,
            in_force_through: engine.state.in_force_through,
            pruned_checks_through: engine.state.pruned_checks_through,
            last_pruned_check: engine.state.last_pruned_check,
        }
    }

    fn assert_matches(self, engine: &SlotsEngine<'_>) {
        assert_eq!(
            Self::capture(engine),
            self,
            "PreparedMarkAndPrune does not match current SlotsEngine state"
        );
    }
}

/// Candidate mark-final / prune transition prepared without mutating live
/// [`SlotsEngine`] state, so callers can persist before swapping memory.
pub struct PreparedMarkAndPrune<'a> {
    base: PreparedBaseSnapshot,
    mark_x: Option<u64>,
    mark_z: Option<u64>,
    new_listed: BTreeMap<u64, Value>,
    new_used_through: u64,
    outcome: PruneOutcome,
    next_pruned_checks_through: Option<u64>,
    next_last_pruned_check: Option<u64>,
    drop_checks_cutoff: Option<u64>,
    dropped_indices: Vec<usize>,
    clear_dirty_amendments: bool,
    compacted: Option<Box<SlotsEngine<'a>>>,
    compacted_snapshot: Option<Box<StoredState>>,
    sends: Vec<Outbound>,
    persistence: PreparedPersistence,
}

impl PreparedMarkAndPrune<'_> {
    pub fn outcome(&self) -> PruneOutcome {
        self.outcome
    }

    pub fn persistence(&self) -> &PreparedPersistence {
        &self.persistence
    }

    pub fn sends(&self) -> &[Outbound] {
        &self.sends
    }

    /// Build the exact full post-transition `StoredState` without mutating
    /// `engine` so callers can persist before swapping live memory. Must be
    /// called before [`SlotsEngine::apply_prepared_mark_and_prune`].
    pub fn full_stored_state(&self, engine: &SlotsEngine<'_>) -> StoredState {
        self.base.assert_matches(engine);
        if let Some(state) = &self.compacted_snapshot {
            return (**state).clone();
        }
        if self.persistence == PreparedPersistence::None {
            return engine.stored_state();
        }
        let mut state = engine.stored_state();
        if !self.dropped_indices.is_empty() {
            let mut drop_pos = 0;
            let mut write = 0;
            for read in 0..state.stored_frames.len() {
                if drop_pos < self.dropped_indices.len() && read == self.dropped_indices[drop_pos] {
                    drop_pos += 1;
                } else {
                    if write != read {
                        state.stored_frames.swap(write, read);
                    }
                    write += 1;
                }
            }
            state.stored_frames.truncate(write);
        }
        state.used_through = self.new_used_through;
        if let Some(z) = self.mark_z {
            state.final_block_z = Some(z);
        }
        if let Some(x) = self.mark_x {
            state.final_x_ms = Some(x);
        }
        state.listed_amendments.extend(self.new_listed.clone());
        state.pruned_checks_through = self.next_pruned_checks_through;
        state.last_pruned_check = self.next_last_pruned_check;
        state
    }
}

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
pub(in crate::v2) fn proves(body: &MessageBody, winner: Value, r: u32) -> bool {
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

pub const DEFAULT_GET_MESSAGES_PORTION_BYTES: usize = MAX_MESSAGE_BYTES;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Position {
    Slot(u64, Digest),
    Check(u64, Digest),
}

/// Outcome of validating one frame inside an [`OpenPortion`].
#[derive(Debug)]
pub enum PortionFrame {
    Checked(Box<CheckedFrame>),
    StoredCheck { sender: ValidatorId, time: u64 },
}

pub(crate) fn stored_frame_position(
    request: &Message,
    answerer: ValidatorId,
    chain: &[u8],
    frame: &[u8],
) -> Result<Option<Position>, Error> {
    let GetMessages {
        first_slot,
        first_time,
        senders,
        start,
        mark,
    } = &request.body
    else {
        return Err(Error::UnsupportedType(request.body.type_code()));
    };
    let Some(prefix) = frame.get(..4) else {
        return Err(Error::Length);
    };
    let declared = u32::from_be_bytes(prefix.try_into().unwrap()) as usize;
    if declared > MAX_MESSAGE_BYTES || declared != frame.len() - 4 {
        return Err(Error::Length);
    }
    let Some(payload) = frame.get(4..).and_then(|b| {
        b.len()
            .checked_sub(postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES)
            .map(|n| &b[..n])
    }) else {
        return Err(Error::Length);
    };
    let Some(header) = payload.strip_prefix(chain) else {
        return Err(Error::WrongChain);
    };
    if header.len() < 41 {
        return Err(Error::Length);
    }
    let sender = ValidatorId(header[..32].try_into().unwrap());
    if sender != answerer && senders.binary_search(&sender).is_err() {
        return Ok(None);
    }
    let slot = u64::from_be_bytes(header[32..40].try_into().unwrap());
    let code = header[40];
    let pos = match code {
        4 if slot == 0 => {
            if header.len() < 49 {
                return Err(Error::Length);
            }
            let time = u64::from_be_bytes(header[41..49].try_into().unwrap());
            if time < *first_time {
                return Ok(None);
            }
            Position::Check(time, Digest::message_payload(payload))
        }
        1..=3 | 5..=13 | 15 | 16 if slot >= *first_slot => {
            Position::Slot(slot, Digest::message_payload(payload))
        }
        _ => return Ok(None),
    };
    let after = match start {
        0 => true,
        1 => pos > Position::Slot(*first_slot, *mark),
        2 => pos > Position::Check(*first_time, *mark),
        _ => return Err(Error::InvalidValueSet),
    };
    Ok(after.then_some(pos))
}

/// Extract `(time, sender, payload)` for a well-framed signed `CHECK`
/// belonging to `chain` without hashing the payload.
pub(super) fn check_frame_header_and_payload<'a>(
    chain: &[u8],
    frame: &'a [u8],
) -> Option<(u64, ValidatorId, &'a [u8])> {
    let prefix = frame.get(..4)?;
    let declared = u32::from_be_bytes(prefix.try_into().unwrap()) as usize;
    if declared > MAX_MESSAGE_BYTES || declared != frame.len() - 4 {
        return None;
    }
    let payload = frame.get(4..).and_then(|b| {
        b.len()
            .checked_sub(postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES)
            .map(|n| &b[..n])
    })?;
    let header = payload.strip_prefix(chain)?;
    if header.len() < 49 || header[32..40] != [0; 8] || header[40] != 4 {
        return None;
    }
    let sender = ValidatorId(header[..32].try_into().unwrap());
    let time = u64::from_be_bytes(header[41..49].try_into().unwrap());
    Some((time, sender, payload))
}

/// Extract `(time, sender, message_digest)` for a well-framed signed `CHECK`
/// belonging to `chain`, using the Appendix A message digest (`Message` with
/// tag, without length prefix or signature).
pub(super) fn check_frame_parts(chain: &[u8], frame: &[u8]) -> Option<(u64, ValidatorId, Digest)> {
    let (time, sender, payload) = check_frame_header_and_payload(chain, frame)?;
    Some((time, sender, Digest::message_payload(payload)))
}

/// Appendix A message digest of a well-framed signed `CHECK` belonging to `chain`.
pub fn check_frame_digest(chain: &[u8], frame: &[u8]) -> Option<Digest> {
    check_frame_parts(chain, frame).map(|(_, _, d)| d)
}

// Both ends apply the same ordered range. A mark need not still be present
// in the answerer's log after a prune or a restart.
pub(crate) fn position(
    request: &Message,
    answerer: ValidatorId,
    m: &Message,
) -> Result<Option<Position>, Error> {
    let GetMessages {
        first_slot,
        first_time,
        senders,
        start,
        mark,
    } = &request.body
    else {
        return Err(Error::UnsupportedType(request.body.type_code()));
    };
    if m.sender != answerer && senders.binary_search(&m.sender).is_err() {
        return Ok(None);
    }
    let pos = match m.body {
        Check { time, .. } if time >= *first_time => Position::Check(time, m.digest()?),
        _ if matches!(m.body.type_code(), 1..=3 | 5..=13 | 15 | 16) && m.slot >= *first_slot => {
            Position::Slot(m.slot, m.digest()?)
        }
        _ => return Ok(None),
    };
    let after = match start {
        0 => true,
        1 => pos > Position::Slot(*first_slot, *mark),
        2 => pos > Position::Check(*first_time, *mark),
        _ => return Err(Error::InvalidValueSet),
    };
    Ok(after.then_some(pos))
}

/// One authenticated GET-MESSAGES exchange. Keep the original request for
/// retry until the last promised message passes every check.
pub struct OpenPortion {
    request: Message,
    digest: Digest,
    answerer: ValidatorId,
    remaining: Option<u32>,
    more: bool,
    last: Option<Position>,
    bytes: usize,
}

impl OpenPortion {
    pub fn new(request: Message, answerer: ValidatorId) -> Result<Self, Error> {
        if !matches!(request.body, GetMessages { .. }) {
            return Err(Error::UnsupportedType(request.body.type_code()));
        }
        Ok(Self {
            digest: request.digest()?,
            request,
            answerer,
            remaining: None,
            more: false,
            last: None,
            bytes: 0,
        })
    }

    pub fn request(&self) -> &Message {
        &self.request
    }
    pub fn awaiting_header(&self) -> bool {
        self.remaining.is_none()
    }
    pub fn complete(&self) -> bool {
        self.remaining == Some(0)
    }

    /// Any error terminates this connection. A forwarded vote always needs
    /// its original signer's key, regardless of the answerer's identity.
    pub fn receive<'a>(
        &mut self,
        frame: &[u8],
        answerer_key: &PublicKey,
        lookup: impl FnOnce(ValidatorId) -> Option<&'a PublicKey>,
        check: CheckCoinKey<'_>,
    ) -> Result<(), Error> {
        self.consume(frame, answerer_key, lookup, check).map(drop)
    }

    pub fn receive_checked<'a>(
        &mut self,
        frame: &[u8],
        answerer_key: &PublicKey,
        lookup: impl FnOnce(ValidatorId) -> Option<&'a PublicKey>,
    ) -> Result<CheckedFrame, Error> {
        self.receive_checked_for(frame, answerer_key, lookup, None)
    }

    pub fn receive_checked_for<'a>(
        &mut self,
        frame: &[u8],
        answerer_key: &PublicKey,
        lookup: impl FnOnce(ValidatorId) -> Option<&'a PublicKey>,
        engine: Option<&SlotsEngine<'_>>,
    ) -> Result<CheckedFrame, Error> {
        let message = self.consume(frame, answerer_key, lookup, &|bytes| {
            engine.is_some_and(|n| n.prepared_coin_key(bytes)) || check_cobalt_coin_key(bytes)
        })?;
        Ok(CheckedFrame::verified(frame, message))
    }

    /// Validate a portion frame while avoiding redundant pair parsing and
    /// ML-DSA-87 re-verification for CHECK frames whose exact signed bytes and
    /// verifying key are already stored in `engine`.
    pub fn receive_portion_frame_for<'a>(
        &mut self,
        frame: &[u8],
        answerer_key: &PublicKey,
        lookup: impl FnOnce(ValidatorId) -> Option<&'a PublicKey>,
        engine: Option<&SlotsEngine<'_>>,
    ) -> Result<PortionFrame, Error> {
        if let (Some(n), Some(eng)) = (self.remaining, engine) {
            if n > 0 {
                let chain = self.request.chain.encode();
                if let Some(payload) = frame.get(4..).and_then(|b| {
                    b.len()
                        .checked_sub(postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES)
                        .map(|len| &b[..len])
                }) {
                    if let Some(header) = payload.strip_prefix(chain.as_slice()) {
                        if header.len() >= 49 && header[32..40] == [0; 8] && header[40] == 4 {
                            let sender = ValidatorId(header[..32].try_into().unwrap());
                            let time = u64::from_be_bytes(header[41..49].try_into().unwrap());
                            if eng.has_stored_check(time, sender, frame) {
                                let bytes = self.bytes + frame.len() - 4;
                                if bytes > MAX_MESSAGE_BYTES {
                                    return Err(Error::MessageTooLarge);
                                }
                                let key = if sender == self.answerer {
                                    answerer_key
                                } else {
                                    lookup(sender).ok_or(Error::WrongSigner)?
                                };
                                let key_matches = eng
                                    .known_keys()
                                    .get(&sender)
                                    .is_some_and(|stored| stored.as_ref() == key);
                                if key_matches {
                                    let pos = stored_frame_position(
                                        &self.request,
                                        self.answerer,
                                        &chain,
                                        frame,
                                    )?
                                    .ok_or(Error::InvalidValueSet)?;
                                    if Some(pos) <= self.last {
                                        return Err(Error::InvalidValueSet);
                                    }
                                    self.bytes = bytes;
                                    self.last = Some(pos);
                                    self.remaining = Some(n - 1);
                                    return Ok(PortionFrame::StoredCheck { sender, time });
                                }
                                // Fall through to full signature verification against the caller's key.
                                let message =
                                    self.consume(frame, answerer_key, |_| Some(key), &|bytes| {
                                        eng.prepared_coin_key(bytes) || check_cobalt_coin_key(bytes)
                                    })?;
                                return Ok(PortionFrame::Checked(Box::new(
                                    CheckedFrame::verified(frame, message),
                                )));
                            }
                        }
                    }
                }
            }
        }
        self.receive_checked_for(frame, answerer_key, lookup, engine)
            .map(|checked| PortionFrame::Checked(Box::new(checked)))
    }

    fn consume<'a>(
        &mut self,
        frame: &[u8],
        answerer_key: &PublicKey,
        lookup: impl FnOnce(ValidatorId) -> Option<&'a PublicKey>,
        check: CheckCoinKey<'_>,
    ) -> Result<Message, Error> {
        let parsed = ParsedFrame::parse(frame, check)?;
        let m = &parsed.message;
        if m.chain != self.request.chain {
            return Err(Error::WrongChain);
        }
        match self.remaining {
            None => {
                let Portion {
                    request_digest,
                    count,
                    more,
                } = m.body
                else {
                    return Err(Error::UnsupportedType(m.body.type_code()));
                };
                if m.sender != self.answerer {
                    return Err(Error::WrongSigner);
                }
                parsed.verify(answerer_key)?;
                if request_digest != self.digest {
                    return Err(Error::InconsistentLog);
                }
                // Even the smallest signed message must include its signature.
                if count as usize
                    > MAX_MESSAGE_BYTES / postfiat_crypto_provider::ML_DSA_87_SIGNATURE_BYTES
                {
                    return Err(Error::MessageTooLarge);
                }
                self.remaining = Some(count);
                self.more = more == 1;
            }
            Some(0) => return Err(Error::InconsistentLog),
            Some(n) => {
                let bytes = self.bytes + frame.len() - 4;
                if bytes > MAX_MESSAGE_BYTES {
                    return Err(Error::MessageTooLarge);
                }
                let key = if m.sender == self.answerer {
                    answerer_key
                } else {
                    lookup(m.sender).ok_or(Error::WrongSigner)?
                };
                parsed.verify(key)?;
                let pos =
                    position(&self.request, self.answerer, m)?.ok_or(Error::InvalidValueSet)?;
                if Some(pos) <= self.last {
                    return Err(Error::InvalidValueSet);
                }
                self.bytes = bytes;
                self.last = Some(pos);
                self.remaining = Some(n - 1);
            }
        }
        Ok(parsed.message)
    }

    /// Repeat an interrupted request verbatim. Only a complete portion
    /// with More set can move the cursor.
    pub fn next_request(&self) -> Option<Message> {
        if !self.complete() {
            return Some(self.request.clone());
        }
        if !self.more {
            return None;
        }
        let mut next = self.request.clone();
        let GetMessages {
            first_slot,
            first_time,
            start,
            mark,
            ..
        } = &mut next.body
        else {
            unreachable!()
        };
        match self.last? {
            Position::Slot(k, d) => {
                *start = 1;
                *first_slot = k;
                *mark = d;
            }
            Position::Check(t, d) => {
                *start = 2;
                *first_time = t;
                *mark = d;
            }
        }
        Some(next)
    }
}

impl<'a> SlotsEngine<'a> {
    pub fn signed_views(&self) -> &BTreeMap<ValidatorId, SignedTrustView> {
        &self.state.signed_views
    }

    pub fn known_keys(&self) -> &BTreeMap<ValidatorId, Box<PublicKey>> {
        &self.keys
    }

    pub(super) fn restore_sync(
        &mut self,
        stored: &StoredState,
        trust: TrustStored,
    ) -> Result<(), Error> {
        let keys = Arc::make_mut(&mut self.keys);
        for (&id, pk) in &stored.known_keys {
            if trust == TrustStored::VerifyAll && ValidatorId::from_public_key(pk.as_ref())? != id {
                return Err(Error::InvalidKey);
            }
            keys.insert(id, pk.clone());
        }
        for (&id, signed) in &stored.signed_views {
            if signed.view().owner != id || signed.view().chain != self.state.views[0].chain {
                return Err(Error::InvalidView);
            }
            let key = keys.get(&id).ok_or(Error::WrongSigner)?;
            if trust == TrustStored::VerifyAll {
                SignedTrustView::decode(&signed.encode(), key.as_ref())?;
            }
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
        if stored.pruned_slots.iter().any(|(k, (v, _))| {
            stored.listed_amendments.get(k) != Some(v)
                || stored
                    .retained_texts
                    .get(&v.amendment_digest)
                    .is_none_or(|a| a.slot != *k)
                || stored.stored_coins.contains_key(k)
        }) {
            return Err(Error::InconsistentLog);
        }
        self.state.pruned_slots = stored.pruned_slots.clone();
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

    /// COB-5 and COB-20 reserve members until every slot using a view is pruned.
    pub fn active_view_members(&self) -> Validators {
        let first_slot = self.lowest_unratified_slot();
        let mut peers = self.view(first_slot).trusted_list();
        for view in self
            .state
            .views
            .iter()
            .filter(|v| v.first_slot > first_slot)
        {
            peers.extend(view.trusted_list());
        }
        // The open and later views are already covered above. Slot zero
        // carries start shares and never reserves a trust view.
        for k in 1..first_slot {
            if !self.is_pruned(k) {
                peers.extend(self.view(k).trusted_list());
            }
        }
        peers
    }

    /// COB-9 (c)-(d) / COB-20 (3): dealers and named holders of every active
    /// coin key (and any key whose removal is not yet listed in a final block).
    /// They receive K-scaled connection point allowances even outside the trust
    /// view, and lose the larger allowance as soon as a final block lists the
    /// removal (without waiting for slot pruning).
    pub fn active_coin_participants(&self) -> Validators {
        let mut active_keys = self.slot_state().coin_keys.clone();
        for (&slot, &val) in self
            .state
            .ratified
            .range(..=self.slot_state().applied_through)
        {
            if self.state.listed_amendments.get(&slot) != Some(&val) {
                if let Some(a) = self.amendment(val.amendment_digest) {
                    if let super::AmendmentBody::RemoveCoinKey { dealer, key } = &a.body {
                        active_keys.insert((*dealer, key.clone()));
                    }
                }
            }
        }
        let mut participants = Validators::new();
        for (dealer, key) in &active_keys {
            participants.insert(*dealer);
            if let Some(subsets) = self.genesis.initial_coin_subsets.get(key) {
                for subset in subsets {
                    participants.extend(subset.members().iter().copied());
                }
            }
        }
        participants
    }

    fn sync_peers(&self) -> Validators {
        let mut peers = self.active_view_members();
        if let Some(book) = &self.state.coin_book {
            book.add_participants(&mut peers);
        }
        peers.remove(&self.owner());
        peers
    }

    /// Fetch these keys before asking for their owners' forwarded votes.
    pub fn missing_view_keys(&self) -> Vec<ValidatorId> {
        self.sync_peers()
            .into_iter()
            .filter(|id| !self.keys.contains_key(id))
            .collect()
    }

    pub fn get_messages_request_for(&self, _peer: ValidatorId) -> Result<Vec<u8>, Error> {
        let first_slot = self.lowest_unratified_slot();
        let first_time = self.first_incomplete_time().ok_or(Error::InvalidTime)?;
        let mut peers = self.sync_peers();
        peers.retain(|id| self.keys.contains_key(id));
        self.request(GetMessages {
            first_slot,
            first_time,
            senders: peers.into_iter().collect(),
            start: 0,
            mark: Digest([0; 48]),
        })
    }

    fn stored_message(&self, frame: &[u8]) -> Result<Message, Error> {
        self.record_parsed_frame();
        Ok(ParsedFrame::parse_run(frame, &|bytes| {
            self.prepared_coin_key(bytes) || (self.check)(bytes)
        })?
        .message)
    }

    /// Answer a previously authenticated request. Count only the signed
    /// plaintexts. A single legal message may exceed a smaller test budget.
    pub fn answer_get_messages_with_limit(
        &self,
        request: &Message,
        portion_max_bytes: usize,
    ) -> Result<Vec<Outbound>, Error> {
        self.answer_get_messages_with_limit_omitting_checks(
            request,
            portion_max_bytes,
            &BTreeSet::new(),
        )
    }

    /// Appendix A (`GET-MESSAGES`): answer a previously authenticated request,
    /// leaving out stored `CHECK`s whose Appendix A message digest appears in
    /// `omit_checks` when `Start` is `0` or `1`. `Start = 2` always includes them.
    pub fn answer_get_messages_with_limit_omitting_checks(
        &self,
        request: &Message,
        portion_max_bytes: usize,
        omit_checks: &BTreeSet<Digest>,
    ) -> Result<Vec<Outbound>, Error> {
        if request.chain != self.state.views[0].chain {
            return Err(Error::WrongChain);
        }
        let GetMessages {
            first_time,
            senders,
            start,
            mark,
            ..
        } = &request.body
        else {
            return Err(Error::UnsupportedType(request.body.type_code()));
        };
        let request_digest = request.digest()?;
        let limit = portion_max_bytes.min(MAX_MESSAGE_BYTES);
        let chain = self.state.views[0].chain.encode();
        let mut ordered = BTreeMap::new();
        let mut bytes = 0;
        let mut omitted = None;
        for (frame_idx, frame) in self.frames.iter().enumerate() {
            // Fast path for stored CHECKs: reuse the cached Appendix A message
            // digest from `check_frames` so omitted or repeated large CHECKs do
            // not re-hash multi-megabyte payloads on every GET-MESSAGES poll.
            let pos = if let Some(cached) = self.cached_check_position(
                frame_idx,
                frame,
                &chain,
                *first_time,
                senders,
                *start,
                *mark,
            ) {
                cached
            } else {
                stored_frame_position(request, self.owner(), &chain, frame)?
            };
            let Some(pos) = pos else {
                continue;
            };
            if *start != 2 {
                if let Position::Check(_, digest) = pos {
                    if omit_checks.contains(&digest) {
                        continue;
                    }
                }
            }
            // Keep the earliest contiguous prefix only. Once a tail item is
            // removed, later insertions must not jump over it.
            if omitted.is_some_and(|first| pos >= first) {
                continue;
            }
            if let std::collections::btree_map::Entry::Vacant(entry) = ordered.entry(pos) {
                entry.insert(frame);
                bytes += frame.len() - 4;
                while bytes > limit && ordered.len() > 1 {
                    let (cut, removed) = ordered.pop_last().unwrap();
                    bytes -= removed.len() - 4;
                    omitted = Some(cut);
                }
            }
        }
        let recipient = Some(request.sender);
        let header = Portion {
            request_digest,
            count: ordered.len() as u32,
            more: u8::from(omitted.is_some()),
        };
        let mut out = Vec::with_capacity(ordered.len() + 1);
        out.push(self.outgoing(recipient, 0, header)?);
        out.extend(ordered.into_values().map(|frame| Outbound {
            recipient,
            frame: frame.clone(),
        }));
        Ok(out)
    }

    fn cached_check_position(
        &self,
        frame_idx: usize,
        frame: &[u8],
        chain: &[u8],
        first_time: u64,
        senders: &[ValidatorId],
        start: u8,
        mark: Digest,
    ) -> Option<Option<Position>> {
        if start > 2 {
            return None;
        }
        let (time, sender, _) = check_frame_header_and_payload(chain, frame)?;
        let &(idx, digest) = self.check_frames.get(&(time, sender))?;
        if idx != frame_idx {
            return None;
        }
        if sender != self.owner() && senders.binary_search(&sender).is_err() {
            return Some(None);
        }
        if time < first_time {
            return Some(None);
        }
        let pos = Position::Check(time, digest);
        if start == 2 && pos <= Position::Check(first_time, mark) {
            return Some(None);
        }
        Some(Some(pos))
    }

    pub fn get_amendment_request(&self, digest: Digest) -> Result<Vec<u8>, Error> {
        self.request(GetAmendment(digest))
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
        self.receive_request_with_limit(frame, peer, key, DEFAULT_GET_MESSAGES_PORTION_BYTES)
    }

    pub fn receive_request_with_limit(
        &mut self,
        frame: &[u8],
        peer: ValidatorId,
        key: &PublicKey,
        limit: usize,
    ) -> Result<Vec<Outbound>, Error> {
        self.receive_request_with_limit_omitting_checks(frame, peer, key, limit, &BTreeSet::new())
    }

    pub fn receive_request_with_limit_omitting_checks(
        &mut self,
        frame: &[u8],
        peer: ValidatorId,
        key: &PublicKey,
        limit: usize,
        omit_checks: &BTreeSet<Digest>,
    ) -> Result<Vec<Outbound>, Error> {
        self.record_parsed_frame();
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
        if matches!(msg.body, GetMessages { .. }) {
            parsed.verify(key)?;
            return self.answer_get_messages_with_limit_omitting_checks(msg, limit, omit_checks);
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
                    self.bump_non_tail_revision();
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
            GetMessages { .. } => {
                return self.answer_get_messages_with_limit(
                    &parsed.message,
                    DEFAULT_GET_MESSAGES_PORTION_BYTES,
                )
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
                    self.bump_non_tail_revision();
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
            .copied()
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
            let key = Self::proof_key(msg);
            let mut ids = self.proof_senders.get(&key).cloned().unwrap_or_default();
            if !ids.insert(msg.sender) {
                return Ok(Vec::new());
            }
            // Sign before committing either the triggering vote or our relay.
            let relay = self.relay_proof(key, &ids)?;
            self.frames.push(frame.to_vec());
            if let Some(send) = &relay {
                ids.insert(self.owner());
                self.frames.push(send.frame.clone());
            }
            self.proof_senders.insert(key, ids);
            return Ok(relay.into_iter().collect());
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
            if let Some(send) = self.relay_proof(key, &self.proof_senders[&key])? {
                let owner = self.owner();
                self.proof_senders.get_mut(&key).unwrap().insert(owner);
                self.frames.push(send.frame.clone());
                out.push(send);
            }
        }
        Ok(())
    }

    fn relay_proof(
        &self,
        key: (u64, u8, u32),
        ids: &Validators,
    ) -> Result<Option<Outbound>, Error> {
        let (k, kind, question) = key;
        let owner = self.owner();
        if ids.contains(&owner) || !self.view(k).has_weak_support(ids) {
            return Ok(None);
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
        self.outgoing(None, k, body).map(Some)
    }

    fn proof_vote(&self, msg: &Message, value: Value, round: u32) -> bool {
        (msg.sender == self.owner() || self.trusts_in_any_view(msg.sender))
            && proves(&msg.body, value, round)
    }

    pub fn slot_proof(&self, slot: u64) -> Option<SlotProof> {
        let value = *self.ratified().get(&slot)?;
        let (_, round) = self.decision(slot)?;
        let mut frames = Vec::new();
        let mut keys = BTreeMap::new();
        for frame in &self.frames {
            let msg = self.stored_message(frame).ok()?;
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
        self.prune_finalized_outcome().map(drop)
    }

    pub fn prune_finalized_outcome(&mut self) -> Result<PruneOutcome, Error> {
        let prepared = self.prepare_prune_finalized()?;
        let (outcome, _) = self.apply_prepared_mark_and_prune(prepared);
        Ok(outcome)
    }

    fn validate_mark_block_final_at(
        &self,
        x: u64,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<BTreeMap<u64, Value>, Error> {
        if !z.is_multiple_of(CHECK_INTERVAL_MS)
            || self.state.final_block_z.is_some_and(|old| z < old)
            || self.state.final_x_ms.is_some_and(|old| x < old)
            || u128::from(x) < u128::from(z) + u128::from(self.genesis.find_delay_ms)
        {
            return Err(Error::InvalidTime);
        }
        let mut new_listed = BTreeMap::new();
        for (k, v) in listed {
            if k == 0 {
                return Err(Error::WrongSlot);
            }
            if v.time < self.genesis.first_time
                || !v.time.is_multiple_of(CHECK_INTERVAL_MS)
                || v.time > z
            {
                return Err(Error::InvalidTime);
            }
            if let Some(old) = self.state.listed_amendments.get(&k) {
                if *old != v {
                    return Err(Error::InconsistentLog);
                }
                continue;
            }
            if new_listed.insert(k, v).is_some_and(|old| old != v) {
                return Err(Error::InconsistentLog);
            }
        }
        Ok(new_listed)
    }

    /// Prepare a standalone `mark_block_final` without mutating live state.
    pub fn prepare_mark_block_final(
        &self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<PreparedMarkAndPrune<'a>, Error> {
        self.prepare_mark_block_final_at(self.default_final_x(z), z, listed)
    }

    /// Prepare a standalone `mark_block_final_at` without mutating live state.
    pub fn prepare_mark_block_final_at(
        &self,
        x: u64,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<PreparedMarkAndPrune<'a>, Error> {
        let new_listed = self.validate_mark_block_final_at(x, z, listed)?;
        let new_used_through = self.state.used_through.max(self.lowest_unratified_slot());
        let base = PreparedBaseSnapshot::capture(self);
        if self.would_advance_in_force(x, &new_listed) && self.open_slot_has_yes() {
            let mut snapshot = self.stored_state();
            snapshot.final_block_z = Some(z);
            snapshot.final_x_ms = Some(x);
            snapshot.used_through = new_used_through;
            snapshot.listed_amendments.extend(new_listed.clone());
            let (restored, sends) = self.rebuild_from_snapshot(&snapshot)?;
            if restored.ratified() != self.ratified() || restored.slot_state() != self.slot_state()
            {
                return Err(Error::InconsistentLog);
            }
            let restored_snapshot = restored.stored_state();
            return Ok(PreparedMarkAndPrune {
                base,
                mark_x: Some(x),
                mark_z: Some(z),
                new_listed,
                new_used_through,
                outcome: PruneOutcome::Compacted,
                next_pruned_checks_through: restored.state.pruned_checks_through,
                next_last_pruned_check: restored.state.last_pruned_check,
                drop_checks_cutoff: None,
                dropped_indices: Vec::new(),
                clear_dirty_amendments: false,
                compacted: Some(Box::new(restored)),
                compacted_snapshot: Some(Box::new(restored_snapshot)),
                sends,
                persistence: PreparedPersistence::Commit,
            });
        }
        let other_changed = self.state.final_block_z != Some(z)
            || new_used_through != self.state.used_through
            || !new_listed.is_empty();
        let persistence = if other_changed {
            PreparedPersistence::Commit
        } else if self.state.final_x_ms != Some(x) {
            PreparedPersistence::FinalXOnly(x)
        } else {
            PreparedPersistence::None
        };
        Ok(PreparedMarkAndPrune {
            base,
            mark_x: Some(x),
            mark_z: Some(z),
            new_listed,
            new_used_through,
            outcome: PruneOutcome::Unchanged,
            next_pruned_checks_through: self.state.pruned_checks_through,
            next_last_pruned_check: self.state.last_pruned_check,
            drop_checks_cutoff: None,
            dropped_indices: Vec::new(),
            clear_dirty_amendments: false,
            compacted: None,
            compacted_snapshot: None,
            sends: Vec::new(),
            persistence,
        })
    }

    /// Prepare `prune_finalized` without mutating live state.
    pub fn prepare_prune_finalized(&self) -> Result<PreparedMarkAndPrune<'a>, Error> {
        self.prepare_prune_with_mark(None, None, BTreeMap::new())
    }

    /// Prepare combined `mark_block_final` + `prune_finalized` as one atomic
    /// persistence step without mutating live state.
    pub fn prepare_mark_block_final_and_prune(
        &self,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<PreparedMarkAndPrune<'a>, Error> {
        self.prepare_mark_block_final_and_prune_at(self.default_final_x(z), z, listed)
    }

    /// Prepare combined `mark_block_final_at` + `prune_finalized` as one atomic
    /// persistence step without mutating live state.
    pub fn prepare_mark_block_final_and_prune_at(
        &self,
        x: u64,
        z: u64,
        listed: impl IntoIterator<Item = (u64, Value)>,
    ) -> Result<PreparedMarkAndPrune<'a>, Error> {
        let new_listed = self.validate_mark_block_final_at(x, z, listed)?;
        self.prepare_prune_with_mark(Some(x), Some(z), new_listed)
    }

    fn final_matches_with_additions(&self, z: u64, new_listed: &BTreeMap<u64, Value>) -> bool {
        if new_listed.is_empty() {
            return self.final_matches(z);
        }
        let mut matched = self.state.listed_matched;
        let mut newly_listed_by_time: BTreeMap<u64, usize> = BTreeMap::new();
        for (&k, &v) in new_listed {
            if self.state.ratified.get(&k) == Some(&v) {
                matched += 1;
                *newly_listed_by_time.entry(v.time).or_default() += 1;
            }
        }
        if matched != self.state.listed_amendments.len() + new_listed.len() {
            return false;
        }
        for (&t, &count) in self.state.unlisted_ratified_times.range(..=z) {
            let newly = newly_listed_by_time.get(&t).copied().unwrap_or(0);
            debug_assert!(newly <= count);
            if count > newly {
                return false;
            }
        }
        true
    }

    fn active_with_listed(&self, k: u64, new_listed: &BTreeMap<u64, Value>) -> bool {
        !self.state.pruned_slots.contains_key(&k)
            && !self.state.ratified.get(&k).is_some_and(|v| {
                new_listed
                    .get(&k)
                    .or_else(|| self.state.listed_amendments.get(&k))
                    == Some(v)
                    && self
                        .state
                        .slots
                        .get(&k)
                        .and_then(|s| s.accepts.get(v))
                        .is_some_and(|ids| ids.contains(&self.owner()))
            })
    }

    fn prepare_prune_with_mark(
        &self,
        mark_x: Option<u64>,
        mark_z: Option<u64>,
        new_listed: BTreeMap<u64, Value>,
    ) -> Result<PreparedMarkAndPrune<'a>, Error> {
        let new_used_through = if mark_z.is_some() {
            self.state.used_through.max(self.lowest_unratified_slot())
        } else {
            self.state.used_through
        };
        let base = PreparedBaseSnapshot::capture(self);
        let non_x_mark_changed = mark_z.is_some()
            && (self.state.final_block_z != mark_z
                || new_used_through != self.state.used_through
                || !new_listed.is_empty());
        let final_x_changed = mark_z.is_some() && self.state.final_x_ms != mark_x;
        let needs_yes_activation = mark_x
            .is_some_and(|x| self.would_advance_in_force(x, &new_listed))
            && self.open_slot_has_yes();
        let Some(z) = mark_z.or(self.state.final_block_z) else {
            return Ok(PreparedMarkAndPrune {
                base,
                mark_x,
                mark_z,
                new_listed,
                new_used_through,
                outcome: PruneOutcome::Unchanged,
                next_pruned_checks_through: self.state.pruned_checks_through,
                next_last_pruned_check: self.state.last_pruned_check,
                drop_checks_cutoff: None,
                dropped_indices: Vec::new(),
                clear_dirty_amendments: false,
                compacted: None,
                compacted_snapshot: None,
                sends: Vec::new(),
                persistence: PreparedPersistence::None,
            });
        };
        let next_pruned_checks_through = if self.final_matches_with_additions(z, &new_listed) {
            Some(z)
        } else {
            self.state.pruned_checks_through
        };
        let checks_through_advances =
            next_pruned_checks_through != self.state.pruned_checks_through;
        // Every stored CHECK frame is indexed in `self.checks` (live `tick_batch`
        // / `authenticated` and `recover` reject or index all CHECKs, and slot 0
        // cannot enter `archived_through`).
        let has_prunable_checks = next_pruned_checks_through.is_some_and(|t| {
            self.checks
                .first_key_value()
                .is_some_and(|(&check_t, _)| check_t <= t)
        });
        // `restore_sync` and this function guarantee `pruned_slots` keys are a
        // subset of `listed_amendments` keys, so equal cardinality means none
        // remain unpruned.
        debug_assert!(self
            .state
            .pruned_slots
            .keys()
            .all(|k| self.state.listed_amendments.contains_key(k)));
        let total_listed = self.state.listed_amendments.len() + new_listed.len();
        let mut newly_pruned = Vec::new();
        if self.state.pruned_slots.len() < total_listed {
            for (&k, &v) in self.state.listed_amendments.iter().chain(new_listed.iter()) {
                if self.active_with_listed(k, &new_listed)
                    || self.state.pruned_slots.contains_key(&k)
                {
                    continue;
                }
                let Some(text) = self.amendment(v.amendment_digest).filter(|a| a.slot == k) else {
                    // Keep the original envelopes until we can persist the winner.
                    continue;
                };
                let (_, round) = self.decision(k).ok_or(Error::InconsistentLog)?;
                newly_pruned.push((k, v, round, text.clone()));
            }
        }
        let build_non_compacted = |outcome: PruneOutcome,
                                   drop_checks_cutoff: Option<u64>,
                                   dropped_indices: Vec<usize>,
                                   next_last_pruned_check: Option<u64>,
                                   clear_dirty_amendments: bool| {
            let full_commit_needed = needs_yes_activation
                || non_x_mark_changed
                || checks_through_advances
                || !dropped_indices.is_empty()
                || next_last_pruned_check != self.state.last_pruned_check;
            let persistence = if full_commit_needed {
                PreparedPersistence::Commit
            } else if final_x_changed {
                match mark_x {
                    Some(x) => PreparedPersistence::FinalXOnly(x),
                    None => PreparedPersistence::Commit,
                }
            } else {
                PreparedPersistence::None
            };
            PreparedMarkAndPrune {
                base,
                mark_x,
                mark_z,
                new_listed: new_listed.clone(),
                new_used_through,
                outcome,
                next_pruned_checks_through,
                next_last_pruned_check,
                drop_checks_cutoff,
                dropped_indices,
                clear_dirty_amendments,
                compacted: None,
                compacted_snapshot: None,
                sends: Vec::new(),
                persistence,
            }
        };

        if !needs_yes_activation
            && self.state.pruned_slots.is_empty()
            && newly_pruned.is_empty()
            && next_pruned_checks_through.is_none()
        {
            return Ok(build_non_compacted(
                PruneOutcome::Unchanged,
                None,
                Vec::new(),
                self.state.last_pruned_check,
                false,
            ));
        }
        // Live `receive_parsed`, `discard_coin`, and `recover` forbid non-proof
        // frames in already-pruned slots, and `mention` skips pruned slots.
        // Thus if no CHECKs or slots can be pruned and no fetched `Amendment`
        // frames need checking, compaction cannot drop any frame.
        if !needs_yes_activation
            && !checks_through_advances
            && !has_prunable_checks
            && newly_pruned.is_empty()
            && !self.prune_amendments_dirty
        {
            return Ok(build_non_compacted(
                PruneOutcome::Unchanged,
                None,
                Vec::new(),
                self.state.last_pruned_check,
                false,
            ));
        }
        if !needs_yes_activation
            && !has_prunable_checks
            && newly_pruned.is_empty()
            && !self.prune_amendments_dirty
        {
            // Only `pruned_checks_through` advances; zero frames, slots, coins,
            // or texts change, so live state already matches a fresh recovery.
            return Ok(build_non_compacted(
                PruneOutcome::MetadataOnly,
                None,
                Vec::new(),
                self.state.last_pruned_check,
                false,
            ));
        }
        if !needs_yes_activation
            && has_prunable_checks
            && newly_pruned.is_empty()
            && !self.prune_amendments_dirty
        {
            let cutoff = next_pruned_checks_through.expect("has_prunable_checks implies cutoff");
            let owner = self.owner();
            let mut needs_rebuild = false;
            let mut dropped_indices = Vec::new();
            let mut next_last_pruned_check = self.state.last_pruned_check;
            for (&time, senders) in self.checks.range(..=cutoff) {
                for (&sender, pairs) in senders {
                    if sender == owner {
                        next_last_pruned_check = next_last_pruned_check.max(Some(time));
                    }
                    if (self.fetched_amendments > 0 && !pairs.is_empty())
                        || (sender != owner
                            && pairs.iter().any(|&(k, d)| {
                                !self.state.pruned_slots.contains_key(&k)
                                    && self
                                        .state
                                        .mentioners
                                        .get(&(k, d))
                                        .is_some_and(|ids| ids.contains(&sender))
                            }))
                    {
                        // Either a fetched Amendment could become unreferenced once this
                        // non-empty CHECK drops, or a peer's expired CHECK still contributes
                        // to `mentioners` for an unpruned slot; fall back to snapshot rebuild
                        // so live state matches cold recovery + compaction exactly.
                        needs_rebuild = true;
                        break;
                    }
                    let &(idx, _) = self
                        .check_frames
                        .get(&(time, sender))
                        .ok_or(Error::InconsistentLog)?;
                    dropped_indices.push(idx);
                }
                if needs_rebuild {
                    break;
                }
            }
            if !needs_rebuild && !dropped_indices.is_empty() {
                dropped_indices.sort_unstable();
                return Ok(build_non_compacted(
                    PruneOutcome::ChecksDropped,
                    Some(cutoff),
                    dropped_indices,
                    next_last_pruned_check,
                    false,
                ));
            }
        }
        let mut snapshot = self.stored_state();
        snapshot.final_block_z = Some(z);
        if let Some(x) = mark_x {
            snapshot.final_x_ms = Some(x);
        }
        snapshot.used_through = new_used_through;
        snapshot.listed_amendments.extend(new_listed.clone());
        snapshot.pruned_checks_through = next_pruned_checks_through;
        for (k, v, round, text) in &newly_pruned {
            snapshot.pruned_slots.insert(*k, (*v, *round));
            snapshot
                .retained_texts
                .insert(v.amendment_digest, text.clone());
            snapshot.stored_coins.remove(k);
            snapshot.slots_with_valid_value.remove(k);
        }
        let mut referenced = snapshot.pending.clone();
        let mut fetched = Vec::new();
        let mut dropped_any_frame = false;
        for frame in std::mem::take(&mut snapshot.stored_frames) {
            let msg = self.stored_message(&frame)?;
            match &msg.body {
                Check { time, .. }
                    if snapshot.pruned_checks_through.is_some_and(|t| *time <= t) =>
                {
                    if msg.sender == self.owner() {
                        snapshot.last_pruned_check = snapshot.last_pruned_check.max(Some(*time));
                    }
                    dropped_any_frame = true;
                    continue;
                }
                Amendment(a) => fetched.push((snapshot.stored_frames.len(), a.slot, a.digest()?)),
                _ => {
                    if let Some(&(v, round)) = snapshot.pruned_slots.get(&msg.slot) {
                        if !self.proof_vote(&msg, v, round) {
                            dropped_any_frame = true;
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
                dropped_any_frame = true;
            }
        }
        if !needs_yes_activation && newly_pruned.is_empty() && !dropped_any_frame {
            let outcome = if checks_through_advances {
                PruneOutcome::MetadataOnly
            } else {
                PruneOutcome::Unchanged
            };
            return Ok(build_non_compacted(
                outcome,
                None,
                Vec::new(),
                self.state.last_pruned_check,
                true,
            ));
        }
        snapshot.stored_frames.retain(|f| !f.is_empty());
        let (mut restored, sends) = self.rebuild_from_snapshot(&snapshot)?;
        if restored.ratified() != self.ratified()
            || restored.slot_state() != self.slot_state()
            || (!needs_yes_activation && sends.iter().any(|send| send.recipient.is_none()))
        {
            return Err(Error::InconsistentLog);
        }
        // A surviving CHECK may mention a losing proposal in a retired slot.
        let state = &mut restored.state;
        state
            .mentioners
            .retain(|(k, _), _| !state.pruned_slots.contains_key(k));
        state.requested.retain(|_, slots| {
            slots.retain(|k| !state.pruned_slots.contains_key(k));
            !slots.is_empty()
        });
        restored.prune_amendments_dirty = false;
        let restored_snapshot = restored.stored_state();
        Ok(PreparedMarkAndPrune {
            base,
            mark_x,
            mark_z,
            new_listed,
            new_used_through,
            outcome: PruneOutcome::Compacted,
            next_pruned_checks_through,
            next_last_pruned_check: restored.state.last_pruned_check,
            drop_checks_cutoff: None,
            dropped_indices: Vec::new(),
            clear_dirty_amendments: false,
            compacted: Some(Box::new(restored)),
            compacted_snapshot: Some(Box::new(restored_snapshot)),
            sends,
            persistence: PreparedPersistence::Commit,
        })
    }

    /// Apply a previously prepared mark/prune transition to live engine memory
    /// (called after durable persistence succeeds). Returns the outcome and the
    /// SHA3-256 hashes of any in-place dropped CHECK frames for O(1) dedup-set
    /// maintenance.
    pub fn apply_prepared_mark_and_prune(
        &mut self,
        prepared: PreparedMarkAndPrune<'a>,
    ) -> (PruneOutcome, Vec<[u8; 32]>) {
        prepared.base.assert_matches(self);
        if let Some(mut restored) = prepared.compacted {
            restored.requested_keys = std::mem::take(&mut self.requested_keys);
            *self = *restored;
            return (PruneOutcome::Compacted, Vec::new());
        }
        if !prepared.new_listed.is_empty() {
            for (k, v) in prepared.new_listed {
                self.state.record_listed(k, v);
            }
            self.bump_non_tail_revision();
        }
        if let Some(z) = prepared.mark_z {
            self.state.final_block_z = Some(z);
            if let Some(x) = prepared.mark_x {
                self.state.final_x_ms = Some(x);
            }
            self.advance_in_force();
            self.advance_time(z);
            self.state.used_through = prepared.new_used_through;
        }
        if prepared.clear_dirty_amendments {
            self.prune_amendments_dirty = false;
        }
        self.state.pruned_checks_through = prepared.next_pruned_checks_through;
        self.state.last_pruned_check = prepared.next_last_pruned_check;
        self.state.last_check_t = self.state.last_check_t.max(prepared.next_last_pruned_check);
        if let Some(cutoff) = prepared.drop_checks_cutoff {
            let dropped_hashes =
                self.drop_expired_checks_in_place(cutoff, &prepared.dropped_indices);
            return (prepared.outcome, dropped_hashes);
        }
        (prepared.outcome, Vec::new())
    }

    fn drop_expired_checks_in_place(
        &mut self,
        cutoff: u64,
        dropped_indices: &[usize],
    ) -> Vec<[u8; 32]> {
        debug_assert!(!dropped_indices.is_empty());
        let mut dropped_sender_by_idx = BTreeMap::new();
        while self
            .checks
            .first_key_value()
            .is_some_and(|(&time, _)| time <= cutoff)
        {
            let (time, senders) = self.checks.pop_first().unwrap();
            for sender in senders.into_keys() {
                if let Some((idx, _)) = self.check_frames.remove(&(time, sender)) {
                    dropped_sender_by_idx.insert(idx, sender);
                }
            }
        }
        debug_assert_eq!(dropped_sender_by_idx.len(), dropped_indices.len());
        for (idx, _) in self.check_frames.values_mut() {
            *idx -= dropped_indices.partition_point(|&d| d < *idx);
        }

        // Update speculation indexes for slot 0 (dropping expired peer CHECKs)
        // and shift frame indices in active/reclaimable speculation lists.
        if let Some(votes0) = self.speculation.votes.get_mut(&0) {
            let mut kept = Vec::with_capacity(votes0.len());
            for &(idx, charged) in votes0.iter() {
                if let Some(&sender) = dropped_sender_by_idx.get(&idx) {
                    if charged {
                        let bytes = self.frames[idx].len() - 4;
                        if let Some(used) = self.speculation.used.get_mut(&sender) {
                            *used = used.saturating_sub(bytes);
                            if *used == 0 {
                                self.speculation.used.remove(&sender);
                            }
                        }
                    }
                } else {
                    let shifted = idx - dropped_indices.partition_point(|&d| d < idx);
                    kept.push((shifted, charged));
                }
            }
            self.speculation.charged_checks = kept
                .iter()
                .enumerate()
                .filter_map(|(pos, &(_, charged))| charged.then_some(pos))
                .collect();
            if kept.is_empty() {
                self.speculation.votes.remove(&0);
            } else {
                *votes0 = kept;
            }
        }
        for (&slot, votes) in &mut self.speculation.votes {
            if slot == 0 {
                continue;
            }
            for (idx, _) in votes.iter_mut() {
                *idx -= dropped_indices.partition_point(|&d| d < *idx);
            }
        }
        for rec in self.speculation.reclaimable.values_mut() {
            for idx in rec.indices.iter_mut() {
                *idx -= dropped_indices.partition_point(|&d| d < *idx);
            }
        }

        // Compact `self.frames` starting at `dropped_indices[0]`, never touching
        // earlier retained proof frames, and hash only the dropped CHECK frames.
        let first = dropped_indices[0];
        let mut dropped_hashes = Vec::with_capacity(dropped_indices.len());
        let mut write = first;
        let mut drop_pos = 0;
        let len = self.frames.len();
        for read in first..len {
            if drop_pos < dropped_indices.len() && read == dropped_indices[drop_pos] {
                dropped_hashes.push(postfiat_crypto_provider::sha3_256_bytes(&self.frames[read]));
                drop_pos += 1;
            } else {
                if write != read {
                    self.frames.swap(write, read);
                }
                write += 1;
            }
        }
        debug_assert_eq!(drop_pos, dropped_indices.len());
        self.frames.truncate(write);
        dropped_hashes
    }
}
