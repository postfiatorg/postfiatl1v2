//! COB-9 and COB-21. The start commitments and local scalars stay separate
//! from the signed log. The latter is sufficient to rebuild all coin mail.
use super::{Outbound, SlotsEngine};
use crate::v2::wire::{
    check_cobalt_coin_key, coin_bit, coin_tag, coin_value, start_coin_tag, AmendmentBody, Chain,
    CheckedFrame, CoinKey, Digest, Error, EssentialSubset, Message, MessageBody, ParsedFrame,
    ValidatorId,
};
use postfiat_crypto_provider::cobalt_coin::{self as crypto, CoinSecretShare};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct CoinSubsetSpec {
    pub subset: EssentialSubset,
    pub commitment: Vec<CoinKey>,
}

impl CoinSubsetSpec {
    fn points(&self) -> Vec<[u8; 96]> {
        self.commitment.iter().map(|p| *p.as_bytes()).collect()
    }
}

fn check_place(subset: &EssentialSubset, place: u16, sender: ValidatorId) -> Result<(), Error> {
    if place == 0 || subset.members().get(usize::from(place) - 1) != Some(&sender) {
        return Err(Error::InvalidSubset);
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct CoinKeySpec {
    pub dealer: ValidatorId,
    pub public_key: CoinKey,
    pub subsets: BTreeMap<Digest, CoinSubsetSpec>,
}

impl CoinKeySpec {
    pub fn validate(&self, chain: &Chain) -> Result<(), Error> {
        if self.subsets.is_empty() || self.subsets.len() > u16::MAX as usize {
            return Err(Error::InvalidSubset);
        }
        for (digest, sharing) in &self.subsets {
            if sharing.subset.digest(chain) != *digest
                || sharing.commitment.len() != sharing.subset.t() + 1
                || sharing.commitment.first() != Some(&self.public_key)
            {
                return Err(Error::InvalidSubset);
            }
            crypto::validate_commitment(&sharing.points()).map_err(|_| Error::InvalidKey)?;
        }
        Ok(())
    }
}

/// Secret values wipe themselves on drop. Never include them in StoredState.
#[derive(Default)]
pub struct LocalCoinSecrets {
    pub dealer_secrets: BTreeMap<CoinKey, CoinSecretShare>,
    pub holder_shares: BTreeMap<(CoinKey, Digest, u16), CoinSecretShare>,
}

impl LocalCoinSecrets {
    pub fn validate(
        &self,
        chain: &Chain,
        owner: ValidatorId,
        specs: &[CoinKeySpec],
    ) -> Result<(), Error> {
        let mut keys = BTreeMap::new();
        if specs.is_empty() || specs.len() > u16::MAX as usize {
            return Err(Error::InvalidGenesis);
        }
        for spec in specs {
            spec.validate(chain)?;
            if keys.insert(&spec.public_key, spec).is_some() {
                return Err(Error::InvalidGenesis);
            }
        }
        for (pk, secret) in &self.dealer_secrets {
            if keys.get(pk).ok_or(Error::InvalidKey)?.dealer != owner
                || secret.public_key().map_err(|_| Error::InvalidKey)? != *pk.as_bytes()
            {
                return Err(Error::InvalidKey);
            }
        }
        for ((pk, digest, place), secret) in &self.holder_shares {
            let sharing = keys
                .get(pk)
                .ok_or(Error::InvalidKey)?
                .subsets
                .get(digest)
                .ok_or(Error::InvalidSubset)?;
            check_place(&sharing.subset, *place, owner)?;
            let expected = crypto::derive_public_share(&sharing.points(), *place)
                .map_err(|_| Error::InvalidKey)?;
            if secret.public_key().map_err(|_| Error::InvalidKey)? != expected {
                return Err(Error::InvalidKey);
            }
        }
        Ok(())
    }
}

struct BookSubset {
    subset: EssentialSubset,
    verifier: crypto::PreparedCoinSubset,
}

struct BookKey {
    dealer: ValidatorId,
    subsets: BTreeMap<Digest, BookSubset>,
}

impl BookKey {
    fn prepare(spec: CoinKeySpec) -> Result<Self, Error> {
        let mut subsets = BTreeMap::new();
        for (digest, sharing) in spec.subsets {
            let verifier =
                crypto::PreparedCoinSubset::new(&sharing.points(), sharing.subset.members().len())
                    .map_err(|_| Error::InvalidKey)?;
            subsets.insert(
                digest,
                BookSubset {
                    subset: sharing.subset,
                    verifier,
                },
            );
        }
        Ok(Self {
            dealer: spec.dealer,
            subsets,
        })
    }

    // Every subset has the same constant term, checked by CoinKeySpec::validate.
    fn constant_verifier(&self) -> Result<&crypto::PreparedCoinSubset, Error> {
        self.subsets
            .first_key_value()
            .map(|(_, s)| &s.verifier)
            .ok_or(Error::InvalidSubset)
    }
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CoinBookSnapshot {
    keys: BTreeMap<CoinKey, (ValidatorId, BTreeMap<Digest, EssentialSubset>)>,
    dealer_secret_keys: BTreeSet<CoinKey>,
    holder_share_keys: BTreeSet<(CoinKey, Digest, u16)>,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CoinMailGroupSnapshot {
    shares: BTreeMap<Digest, BTreeMap<u16, [u8; 48]>>,
    senders: BTreeSet<ValidatorId>,
    whole: Option<[u8; 48]>,
}

pub(super) struct CoinBook {
    keys: BTreeMap<CoinKey, BookKey>,
    secrets: LocalCoinSecrets,
}

impl CoinBook {
    #[cfg(test)]
    pub(super) fn test_snapshot(&self) -> CoinBookSnapshot {
        let Self { keys, secrets } = self;
        let LocalCoinSecrets {
            dealer_secrets,
            holder_shares,
        } = secrets;
        CoinBookSnapshot {
            keys: keys
                .iter()
                .map(|(pk, book_key)| {
                    let BookKey { dealer, subsets } = book_key;
                    let sub_map = subsets
                        .iter()
                        .map(|(&d, s)| {
                            let BookSubset {
                                subset,
                                verifier: _,
                            } = s;
                            (d, subset.clone())
                        })
                        .collect();
                    (pk.clone(), (*dealer, sub_map))
                })
                .collect(),
            dealer_secret_keys: dealer_secrets.keys().cloned().collect(),
            holder_share_keys: holder_shares.keys().cloned().collect(),
        }
    }
    pub(super) fn participant(&self, pk: &CoinKey, sender: ValidatorId) -> bool {
        self.keys.get(pk).is_some_and(|key| {
            key.dealer == sender
                || key
                    .subsets
                    .values()
                    .any(|s| s.subset.members().binary_search(&sender).is_ok())
        })
    }

    pub(super) fn add_participants(&self, peers: &mut BTreeSet<ValidatorId>) {
        for key in self.keys.values() {
            peers.insert(key.dealer);
            for sharing in key.subsets.values() {
                peers.extend(sharing.subset.members());
            }
        }
    }

    fn verify(&self, msg: &Message) -> Result<Contribution, Error> {
        match &msg.body {
            MessageBody::Share {
                tag,
                public_key,
                subset_digest,
                place,
                share,
            } => {
                let key = self.keys.get(public_key).ok_or(Error::InvalidKey)?;
                let sharing = key.subsets.get(subset_digest).ok_or(Error::InvalidSubset)?;
                check_place(&sharing.subset, *place, msg.sender)?;
                if msg.slot == 0 && *tag != start_coin_tag(&msg.chain, public_key) {
                    return Err(Error::UnexpectedCoin);
                }
                let checked = sharing
                    .verifier
                    .verify_share(*place, &tag.0, share)
                    .map_err(|_| Error::InvalidSignature)?;
                Ok(Contribution::Share(*subset_digest, *place, checked))
            }
            MessageBody::Coin {
                tag,
                public_key,
                signature,
            } => {
                let key = self.keys.get(public_key).ok_or(Error::InvalidKey)?;
                key.constant_verifier()?
                    .verify_coin(&tag.0, signature)
                    .map_err(|_| Error::InvalidSignature)?;
                Ok(Contribution::Coin(*signature))
            }
            _ => Err(Error::UnexpectedCoin),
        }
    }
}

type Signature = [u8; 48];
type Group = (Digest, CoinKey);

enum Contribution {
    Share(Digest, u16, crypto::VerifiedShare),
    Coin(Signature),
}

#[derive(Default, Clone)]
struct Signatures {
    // The authenticated place uniquely identifies the sender within a subset.
    shares: BTreeMap<Digest, BTreeMap<u16, crypto::VerifiedShare>>,
    senders: BTreeSet<ValidatorId>,
    whole: Option<Signature>,
}

pub(super) struct CoinMailUndo {
    pub(super) slot: u64,
    pub(super) created_slot: bool,
    pub(super) group: Group,
    prev: Option<Rc<Signatures>>,
}

#[derive(Default, Clone)]
pub(super) struct CoinMail {
    groups: BTreeMap<Group, Rc<Signatures>>,
}

impl CoinMail {
    pub(super) fn contains_key(&self, key: &CoinKey) -> bool {
        self.groups.keys().any(|(_, pk)| pk == key)
    }

    pub(super) fn rollback_group(&mut self, undo: CoinMailUndo) {
        match undo.prev {
            Some(prev) => {
                self.groups.insert(undo.group, prev);
            }
            None => {
                self.groups.remove(&undo.group);
            }
        }
    }

    #[cfg(test)]
    pub(super) fn test_snapshot(&self) -> BTreeMap<(Digest, CoinKey), CoinMailGroupSnapshot> {
        let Self { groups } = self;
        groups
            .iter()
            .map(|(group, sigs)| {
                let Signatures {
                    shares,
                    senders,
                    whole,
                } = sigs.as_ref();
                let shares = shares
                    .iter()
                    .map(|(&sub, map)| {
                        (
                            sub,
                            map.iter()
                                .map(|(&place, verified)| (place, verified.to_bytes()))
                                .collect(),
                        )
                    })
                    .collect();
                (
                    group.clone(),
                    CoinMailGroupSnapshot {
                        shares,
                        senders: senders.clone(),
                        whole: *whole,
                    },
                )
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.groups
            .values()
            .map(|g| g.senders.len() + g.shares.values().map(BTreeMap::len).sum::<usize>())
            .sum()
    }

    // Match record's identities. A whole signature can have several relays,
    // each of which contributes its own signed envelope to the log.
    fn check_duplicate(&self, msg: &Message, book: &CoinBook) -> Result<(), Error> {
        match &msg.body {
            MessageBody::Share {
                tag,
                public_key,
                subset_digest,
                place,
                share,
            } if self.has_share(*tag, public_key, *subset_digest, *place) => {
                // The stored share proves this subset exists. Only its holder
                // can repeat it, even when the envelope has a fresh signature.
                let sharing = &book.keys[public_key].subsets[subset_digest];
                check_place(&sharing.subset, *place, msg.sender)?;
                let group = &self.groups[&(*tag, public_key.clone())];
                if group.shares[subset_digest][place].to_bytes() != *share {
                    return Err(Error::InvalidSignature);
                }
                Err(Error::Duplicate)
            }
            MessageBody::Coin {
                tag,
                public_key,
                signature,
            } if self.has_coin(*tag, public_key, msg.sender) => {
                if self.groups[&(*tag, public_key.clone())].whole != Some(*signature) {
                    return Err(Error::InvalidSignature);
                }
                Err(Error::Duplicate)
            }
            _ => Ok(()),
        }
    }

    fn record(&mut self, sender: ValidatorId, group: Group, contribution: Contribution) -> bool {
        let signatures = Rc::make_mut(self.groups.entry(group).or_default());
        match contribution {
            Contribution::Share(subset_digest, place, share) => {
                let shares = signatures.shares.entry(subset_digest).or_default();
                if shares.contains_key(&place) {
                    return false;
                }
                shares.insert(place, share);
            }
            Contribution::Coin(signature) => {
                if !signatures.senders.insert(sender) {
                    return false;
                }
                signatures.whole = Some(signature);
            }
        }
        true
    }

    fn record_undo(
        &mut self,
        slot: u64,
        created_slot: bool,
        sender: ValidatorId,
        group: Group,
        contribution: Contribution,
    ) -> Option<CoinMailUndo> {
        let prev = self.groups.get(&group).cloned();
        if !self.record(sender, group.clone(), contribution) {
            return None;
        }
        Some(CoinMailUndo {
            slot,
            created_slot,
            group,
            prev,
        })
    }

    fn has_share(&self, tag: Digest, key: &CoinKey, subset: Digest, place: u16) -> bool {
        self.groups
            .get(&(tag, key.clone()))
            .and_then(|g| g.shares.get(&subset))
            .is_some_and(|s| s.contains_key(&place))
    }

    fn has_coin(&self, tag: Digest, key: &CoinKey, sender: ValidatorId) -> bool {
        self.groups
            .get(&(tag, key.clone()))
            .is_some_and(|g| g.senders.contains(&sender))
    }
}

/// One way to complete an outstanding signature. Never pool different sharings.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct CoinWait {
    pub slot: u64,
    pub tag: String,
    pub public_key: String,
    pub subset_digest: String,
    pub collected: usize,
    pub required: usize,
}

impl SlotsEngine<'_> {
    // Only exact encodings from the validated book can skip the wire G2 check.
    pub(super) fn prepared_coin_key(&self, bytes: &[u8; 96]) -> bool {
        self.state
            .coin_book
            .as_ref()
            .is_some_and(|book| book.keys.contains_key(bytes))
    }

    pub fn check_coin_gossip(&self, frame: &[u8]) -> Result<CheckedFrame, Error> {
        CheckedFrame::coin_with_check(frame, &|bytes| {
            self.prepared_coin_key(bytes) || check_cobalt_coin_key(bytes)
        })
    }

    /// A dealer or holder may be outside the current trust view. Allow
    /// discovery of its signing key before verifying the specific group.
    pub fn is_coin_participant(&self, id: ValidatorId) -> bool {
        self.state
            .coin_book
            .as_ref()
            .is_some_and(|book| book.keys.keys().any(|key| book.participant(key, id)))
    }

    pub fn attach_coin_book(
        &mut self,
        specs: Vec<CoinKeySpec>,
        secrets: LocalCoinSecrets,
    ) -> Result<Vec<Outbound>, Error> {
        secrets.validate(&self.state.views[0].chain, self.owner(), &specs)?;
        if specs.len() != self.genesis.initial_coin_keys.len()
            || specs.iter().any(|s| {
                !self.genesis.initial_validators.contains_key(&s.dealer)
                    || !self
                        .genesis
                        .initial_coin_keys
                        .contains(&(s.dealer, s.public_key.clone()))
                    || !self
                        .genesis
                        .initial_coin_subsets
                        .get(&s.public_key)
                        .is_some_and(|sets| {
                            let digests: BTreeSet<_> = sets
                                .iter()
                                .map(|set| set.digest(&self.state.views[0].chain))
                                .collect();
                            digests.iter().eq(s.subsets.keys())
                        })
            })
        {
            return Err(Error::InvalidGenesis);
        }
        let keys = specs
            .into_iter()
            .map(|key| Ok((key.public_key.clone(), BookKey::prepare(key)?)))
            .collect::<Result<_, Error>>()?;
        self.resume_coin_book(Some(Rc::new(CoinBook { keys, secrets })))
    }

    pub(super) fn resume_coin_book(
        &mut self,
        book: Option<Rc<CoinBook>>,
    ) -> Result<Vec<Outbound>, Error> {
        let Some(book) = book else {
            return Ok(Vec::new());
        };
        if self.state.coin_book.is_some() {
            return Err(Error::InvalidGenesis);
        }
        let mut mail = BTreeMap::new();
        for frame in &self.frames {
            self.record_parsed_frame();
            let msg = ParsedFrame::parse_run(frame, &|bytes| {
                book.keys.keys().any(|k| k.as_bytes() == bytes) || (self.check)(bytes)
            })?
            .message;
            let (tag, pk) = match &msg.body {
                MessageBody::Share {
                    tag, public_key, ..
                }
                | MessageBody::Coin {
                    tag, public_key, ..
                } => (*tag, public_key),
                _ => continue,
            };
            // The signed envelope was checked on load. Former trusted relays
            // can remain in the log, but cannot vote under a replacement view.
            self.record_coin_check();
            let checked = book.verify(&msg)?;
            if msg.sender != self.owner()
                && !book.participant(pk, msg.sender)
                && !self.view(msg.slot).trusts(msg.sender)
            {
                if !self
                    .state
                    .views
                    .iter()
                    .any(|v| v.first_slot <= msg.slot && v.trusts(msg.sender))
                {
                    return Err(Error::InconsistentLog);
                }
                continue;
            }
            if !mail
                .entry(msg.slot)
                .or_insert_with(CoinMail::default)
                .record(msg.sender, (tag, pk.clone()), checked)
            {
                return Err(Error::InconsistentLog);
            }
        }
        self.check_saved_coins(&mail)?;
        self.stage(|next| {
            next.attach_coin_book_staged(book, mail);
            Ok(Vec::new())
        })
    }

    // COB-5: a delivered coin always has our own durable COIN for each
    // contributing key. Check the result without touching the frozen estimate.
    // A missing earlier proof can leave the restored projection behind our
    // own history. In that case our signed records still bind the key set.
    fn check_saved_coins(&self, mail: &BTreeMap<u64, CoinMail>) -> Result<(), Error> {
        let mut active: BTreeSet<_> = self
            .genesis
            .initial_coin_keys
            .iter()
            .map(|(_, pk)| pk)
            .collect();
        let mut prefix = self.ratified().iter().peekable();
        for (k, decisions) in self.stored_coins() {
            while let Some((_, v)) = prefix.next_if(|(slot, _)| **slot < k) {
                if let Some(AmendmentBody::RemoveCoinKey { key, .. }) =
                    self.amendment(v.amendment_digest).map(|a| &a.body)
                {
                    active.remove(key);
                }
            }
            let saved = mail.get(&k).ok_or(Error::InconsistentLog)?;
            let check = |q, r| {
                let tag = coin_tag(&self.state.views[0].chain, k, q, r)?;
                let signed: BTreeMap<_, _> = saved
                    .groups
                    .iter()
                    .filter_map(|((t, pk), group)| {
                        (*t == tag && group.senders.contains(&self.owner()))
                            .then_some((pk, group.whole?))
                    })
                    .collect();
                if signed.is_empty()
                    || (k <= self.slot_state().applied_through + 1
                        && !signed.keys().eq(active.iter()))
                {
                    return Err(Error::InconsistentLog);
                }
                coin_value(tag, &signed.into_values().collect::<Vec<_>>())
            };
            for (q, d) in decisions.binary {
                if coin_bit(check(q, Some(d.round))?) != d.coin {
                    return Err(Error::InconsistentLog);
                }
            }
            for d in decisions.value {
                if check(d.round, None)?.0 != d.coin {
                    return Err(Error::InconsistentLog);
                }
            }
        }
        Ok(())
    }

    pub fn missing_local_coin_keys(&self) -> Vec<&CoinKey> {
        let Some(book) = &self.state.coin_book else {
            return Vec::new();
        };
        self.slot_state()
            .coin_keys
            .iter()
            .filter_map(|(_, pk)| {
                book.keys[pk]
                    .subsets
                    .iter()
                    .any(|(digest, sharing)| {
                        sharing
                            .subset
                            .members()
                            .binary_search(&self.owner())
                            .is_ok_and(|i| {
                                !book.secrets.holder_shares.contains_key(&(
                                    pk.clone(),
                                    *digest,
                                    i as u16 + 1,
                                ))
                            })
                    })
                    .then_some(pk)
            })
            .collect()
    }

    fn coin_requests(&self, k: u64) -> impl Iterator<Item = (u32, Option<u32>)> {
        self.awaiting_binary_coins(k)
            .into_iter()
            .map(|(q, r)| (q, Some(r)))
            .chain(self.awaiting_value_coins(k).into_iter().map(|q| (q, None)))
    }

    pub fn pending_coin_keys(&self) -> Vec<CoinWait> {
        use postfiat_crypto_provider::bytes_to_hex;
        let Some(book) = &self.state.coin_book else {
            return Vec::new();
        };
        let k = self.lowest_unratified_slot();
        let mut waits = Vec::new();
        for (q, r) in self.coin_requests(k) {
            let tag = Digest::coin_tag(&self.state.views[0].chain, k, q, r);
            for (_, pk) in &self.slot_state().coin_keys {
                let group = self
                    .state
                    .coin_mail
                    .get(&k)
                    .and_then(|m| m.groups.get(&(tag, pk.clone())));
                if group.is_some_and(|g| g.whole.is_some()) {
                    continue;
                }
                for (digest, sharing) in &book.keys[pk].subsets {
                    waits.push(CoinWait {
                        slot: k,
                        tag: bytes_to_hex(&tag.0),
                        public_key: bytes_to_hex(pk.as_bytes()),
                        subset_digest: bytes_to_hex(&digest.0),
                        collected: group
                            .and_then(|g| g.shares.get(digest))
                            .map_or(0, BTreeMap::len),
                        required: sharing.subset.t() + 1,
                    });
                }
            }
        }
        waits
    }

    pub fn coin_shares_still_needed(&self) -> bool {
        self.state.coin_book.as_ref().is_some_and(|book| {
            book.secrets.holder_shares.keys().any(|(pk, _, _)| {
                !self.state.listed_amendments.iter().any(|(k, value)| {
                    self.ratified().get(k) == Some(value)
                        && self.amendment(value.amendment_digest).is_some_and(|a| {
                            matches!(&a.body, AmendmentBody::RemoveCoinKey { dealer, key }
                                if key == pk && *dealer == book.keys[pk].dealer)
                        })
                })
            })
        })
    }

    /// COB-21. Produce the holder's own signed, durable slot-zero proofs.
    pub fn start_shares(&mut self) -> Result<Vec<Outbound>, Error> {
        let book = self.state.coin_book.clone().ok_or(Error::InvalidGenesis)?;
        self.stage(|next| {
            let mut out = Vec::new();
            for ((pk, digest, place), secret) in &book.secrets.holder_shares {
                let tag = start_coin_tag(&next.state.views[0].chain, pk);
                next.sign_share(0, tag, pk, *digest, *place, secret, &mut out)?;
            }
            Ok(out)
        })
    }

    pub fn verify_start_share(&self, frame: &[u8]) -> Result<Message, Error> {
        let msg = self.verify(ParsedFrame::parse(frame, self.check)?)?;
        if msg.slot != 0 || !matches!(msg.body, MessageBody::Share { .. }) {
            return Err(Error::WrongSlot);
        }
        self.state
            .coin_book
            .as_ref()
            .ok_or(Error::InvalidGenesis)?
            .verify(&msg)?;
        Ok(msg)
    }

    // An early, well-formed contribution can be buffered, but only its own
    // coin step with a fully applied prefix releases the signer's bytes.
    pub(super) fn coin_support(&self, msg: &Message) -> Result<bool, Error> {
        let (tag, pk) = match &msg.body {
            MessageBody::Share {
                tag,
                public_key,
                subset_digest,
                place,
                ..
            } => {
                // During unordered recovery the book isn't attached yet.
                // Its subsets must match these same start declarations.
                let subset = if let Some(book) = &self.state.coin_book {
                    book.keys
                        .get(public_key)
                        .ok_or(Error::InvalidKey)?
                        .subsets
                        .get(subset_digest)
                        .map(|s| &s.subset)
                } else {
                    self.genesis
                        .initial_coin_subsets
                        .get(public_key)
                        .and_then(|sets| {
                            sets.iter().find(|s| s.digest(&msg.chain) == *subset_digest)
                        })
                }
                .ok_or(Error::InvalidSubset)?;
                check_place(subset, *place, msg.sender)?;
                (*tag, public_key)
            }
            MessageBody::Coin {
                tag, public_key, ..
            } => (*tag, public_key),
            _ => return Err(Error::UnexpectedCoin),
        };
        if !self.slot_state().coin_keys.iter().any(|(_, key)| key == pk) {
            return Err(Error::InvalidKey);
        }
        // A digest cannot distinguish a later round from an invented tag.
        // Neither is exempt until this exact coin is requested or consumed.
        Ok(self.can_take_coin(msg.slot) && self.coin_step(msg.slot, tag))
    }

    // Gossip and portions have passed wire and envelope checks. Only pair
    // contributions we can keep. Start proofs use verify_start_share.
    fn discard_coin(&self, msg: &Message, key: &CoinKey, frame: &[u8]) -> bool {
        msg.slot == 0
            || msg.slot < self.lowest_unratified_slot()
            || self.too_far_ahead(msg.slot)
            || msg.sender == self.owner()
            || !self.listens(msg)
            || !self.active(msg.slot)
            || !self.slot_state().coin_keys.iter().any(|(_, pk)| pk == key)
            || (self.exceeds_budget(msg.slot, msg.sender, frame)
                && self.speculative(msg) == Some(true))
    }

    pub(super) fn receive_coin(
        &mut self,
        msg: &Message,
        frame: &[u8],
    ) -> Result<Vec<Outbound>, Error> {
        let k = msg.slot;
        let (tag, pk) = match &msg.body {
            MessageBody::Coin {
                tag, public_key, ..
            }
            | MessageBody::Share {
                tag, public_key, ..
            } => (*tag, public_key),
            _ => return Err(Error::UnexpectedCoin),
        };
        if self.discard_coin(msg, pk, frame) {
            return Ok(Vec::new());
        }
        let book = self.state.coin_book.as_ref().ok_or(Error::InvalidKey)?;
        if let Some(mail) = self.state.coin_mail.get(&k) {
            mail.check_duplicate(msg, book)?;
        }
        // Only a supported coin or a reclamation can change other log entries.
        let stage = self.coin_support(msg)? || self.over_limit(msg.sender, frame);
        self.record_coin_check();
        let checked = book.verify(msg)?;
        let append = |next: &mut Self| {
            let inserted = next.record_coin_mail(k, msg.sender, (tag, pk.clone()), checked);
            debug_assert!(
                inserted,
                "check_duplicate agreed to a repeated contribution"
            );
            next.frames.push(frame.to_vec());
            Ok(Vec::new())
        };
        if stage {
            return self.stage(append);
        }
        // Append speculative mail in place to avoid staging overhead for each
        // unknown tag.
        let open = self.lowest_unratified_slot();
        let bytes = frame.len() - 4;
        let frame_index = self.frames.len();
        let pos = self
            .speculation
            .index(open, (k, msg.sender, true), frame_index, bytes);
        if k == open {
            if let Some(pos) = pos {
                self.speculation
                    .register_wait(super::WaitKey::CoinTag(tag), pos);
            }
        }
        *self.speculation.used.entry(msg.sender).or_default() += bytes;
        append(self)
    }

    fn record_coin_mail(
        &mut self,
        k: u64,
        sender: ValidatorId,
        group: Group,
        contribution: Contribution,
    ) -> bool {
        let staging = self.is_staging();
        let created_slot = !self.state.coin_mail.contains_key(&k);
        let mail = self.state.coin_mail.entry(k).or_default();
        if staging {
            if let Some(undo) = mail.record_undo(k, created_slot, sender, group, contribution) {
                self.push_undo(super::StageOp::CoinMailGroup(undo));
                true
            } else {
                if created_slot {
                    self.state.coin_mail.remove(&k);
                }
                false
            }
        } else {
            let inserted = mail.record(sender, group, contribution);
            if !inserted && created_slot {
                self.state.coin_mail.remove(&k);
            }
            inserted
        }
    }

    fn emit_coin_message(
        &mut self,
        k: u64,
        body: MessageBody,
        out: &mut Vec<Outbound>,
    ) -> Result<(), Error> {
        let owner = self.owner();
        let (tag, key, contribution) = match &body {
            MessageBody::Share {
                tag,
                public_key,
                subset_digest,
                place,
                share,
            } => {
                let book = self.state.coin_book.as_ref().ok_or(Error::InvalidGenesis)?;
                let sharing = &book.keys[public_key].subsets[subset_digest];
                let checked = sharing
                    .verifier
                    .verify_share(*place, &tag.0, share)
                    .map_err(|_| Error::InvalidSignature)?;
                (
                    *tag,
                    public_key.clone(),
                    Contribution::Share(*subset_digest, *place, checked),
                )
            }
            // Dealer signatures are local. Relayed signatures already passed
            // the pairing check at receipt or interpolation.
            MessageBody::Coin {
                tag,
                public_key,
                signature,
            } => (*tag, public_key.clone(), Contribution::Coin(*signature)),
            _ => return Err(Error::UnexpectedCoin),
        };
        if self.record_coin_mail(k, owner, (tag, key), contribution) {
            let send = self.outgoing(None, k, body)?;
            self.state.used_through = self.state.used_through.max(k);
            self.frames.push(send.frame.clone());
            out.push(send);
        }
        Ok(())
    }

    fn sign_share(
        &mut self,
        k: u64,
        tag: Digest,
        pk: &CoinKey,
        subset_digest: Digest,
        place: u16,
        secret: &CoinSecretShare,
        out: &mut Vec<Outbound>,
    ) -> Result<(), Error> {
        if self
            .state
            .coin_mail
            .get(&k)
            .is_some_and(|m| m.has_share(tag, pk, subset_digest, place))
        {
            return Ok(());
        }
        let share = secret.sign_tag(&tag.0).map_err(|_| Error::InvalidKey)?;
        self.emit_coin_message(
            k,
            MessageBody::Share {
                tag,
                public_key: pk.clone(),
                subset_digest,
                place,
                share,
            },
            out,
        )
    }

    fn sign_requested(
        &mut self,
        k: u64,
        tag: Digest,
        active: &BTreeSet<CoinKey>,
        secrets: &LocalCoinSecrets,
        out: &mut Vec<Outbound>,
    ) -> Result<(), Error> {
        for ((pk, digest, place), secret) in &secrets.holder_shares {
            if active.contains(pk) {
                self.sign_share(k, tag, pk, *digest, *place, secret, out)?;
            }
        }
        for (pk, secret) in &secrets.dealer_secrets {
            if !active.contains(pk)
                || self
                    .state
                    .coin_mail
                    .get(&k)
                    .is_some_and(|m| m.has_coin(tag, pk, self.owner()))
            {
                continue;
            }
            let signature = secret.sign_tag(&tag.0).map_err(|_| Error::InvalidKey)?;
            self.emit_coin_message(
                k,
                MessageBody::Coin {
                    tag,
                    public_key: pk.clone(),
                    signature,
                },
                out,
            )?;
        }
        Ok(())
    }

    fn relay_coins(
        &mut self,
        k: u64,
        tag: Digest,
        active: &BTreeSet<CoinKey>,
        book: &CoinBook,
        out: &mut Vec<Outbound>,
    ) -> Result<(), Error> {
        for pk in active {
            let Some(signatures) = self
                .state
                .coin_mail
                .get(&k)
                .and_then(|mail| mail.groups.get(&(tag, pk.clone())))
            else {
                continue;
            };
            if signatures.senders.contains(&self.owner()) {
                continue;
            }
            let mut whole = signatures.whole;
            if whole.is_none() {
                for (digest, shares) in &signatures.shares {
                    let sharing = &book.keys[pk].subsets[digest];
                    let threshold = sharing.subset.t() + 1;
                    if shares.len() >= threshold {
                        let parts: Vec<_> = shares.values().take(threshold).copied().collect();
                        whole = Some(
                            sharing
                                .verifier
                                .combine_verified_shares(&tag.0, &parts)
                                .map_err(|_| Error::InvalidSignature)?,
                        );
                        break;
                    }
                }
            }
            if let Some(signature) = whole {
                self.emit_coin_message(
                    k,
                    MessageBody::Coin {
                        tag,
                        public_key: pk.clone(),
                        signature,
                    },
                    out,
                )?;
            }
        }
        Ok(())
    }

    // Run to quiescence inside stage. Re-read both the prefix and the
    // waiting rounds after each delivery: either may have changed.
    pub(super) fn drive_coins(&mut self, out: &mut Vec<Outbound>) -> Result<(), Error> {
        let Some(book) = self.state.coin_book.clone() else {
            return Ok(());
        };
        loop {
            let k = self.lowest_unratified_slot();
            if !self.can_take_coin(k) {
                break;
            }
            let active: BTreeSet<_> = self
                .slot_state()
                .coin_keys
                .iter()
                .map(|(_, key)| key.clone())
                .collect();
            let mut requests = Vec::new();
            for (q, r) in self.coin_requests(k) {
                let tag = coin_tag(&self.state.views[0].chain, k, q, r)?;
                self.sign_requested(k, tag, &active, &book.secrets, out)?;
                self.relay_coins(k, tag, &active, &book, out)?;
                requests.push((q, r, tag));
            }
            let Some((q, r, tag, sigs)) = requests.into_iter().find_map(|(q, r, tag)| {
                let mail = self.state.coin_mail.get(&k)?;
                let sigs = active
                    .iter()
                    .map(|key| mail.groups.get(&(tag, key.clone()))?.whole)
                    .collect::<Option<Vec<_>>>()?;
                Some((q, r, tag, sigs))
            }) else {
                break;
            };
            let coin = coin_value(tag, &sigs)?;
            let sends = match r {
                Some(round) => self.supply_binary_coin_staged(k, q, round, coin_bit(coin))?,
                None => self.supply_value_coin_staged(k, q, coin.0)?,
            };
            self.collect(k, &sends);
            out.extend(sends);
            self.advance_prefix(out)?;
            if k != self.lowest_unratified_slot() {
                self.request_missing_ratified_texts(out)?;
            }
        }
        Ok(())
    }
}
