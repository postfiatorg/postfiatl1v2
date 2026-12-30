//! BLK-3, BLK-8, COB-17 (4)-(5) and COB-21 (5)-(9) against a small FastPay
//! handover interface. Pure header/payload/vote codecs and 3-block handover
//! checks (H, H + 1, H + 2), with zero I/O or clock dependencies.

use std::collections::{BTreeMap, BTreeSet};

use postfiat_crypto_provider::{
    bytes_to_hex, hash_bytes, sha3_256_bytes, signature, SignatureScheme::MlDsa87,
    ML_DSA_87_SIGNATURE_BYTES,
};

use super::blocks::{AppliedBlockEffects, CobaltBlock, FastPayPhase};
use super::slots::CHECK_INTERVAL_MS as STEP;
use super::start_state::{
    escape_json_str, BlockCInstallation, CommitteeTarget, GovernanceHashAlgorithm,
    GovernanceMember, ML_DSA_87_SCHEME_TAG,
};
use super::wire::{
    amendment_list_digest, validate_block_key, validate_bridge_key, AmendmentBody, BridgeKey,
    Chain, Digest, Error, PublicKey, ValidatorId,
};

pub const FASTPAY_COMMITTEE_TAG: &str = "postfiat.fastpay.committee.v2";
pub const FASTPAY_PAYLOAD_TAG: &str = "postfiat.fastpay.payload.v2";
pub const FASTPAY_READY_LIST_TAG: &str = "postfiat.fastpay.ready-list.v2";
pub const FASTPAY_END_LIST_TAG: &str = "postfiat.fastpay.end-list.v2";
pub const FASTPAY_CONTENTS_TAG: &str = "postfiat.fastpay.contents.v2";
pub const FASTPAY_BLOCK_ID_TAG: &str = "postfiat.consensus.block-id.fastpay.v2";
pub const CONSENSUS_DOMAIN_SCHEMA: &str = "postfiat-consensus-domain-v2";
pub const CONSENSUS_VOTE_SCHEMA: &str = "postfiat-consensus-vote-v2";
pub const CONSENSUS_VOTE_CONTEXT: &[u8] = b"postfiat-l1-v2/consensus-vote/v2";
pub const FINALITY_PAYLOAD_PREFIX: &str = "postfiat.finality.payload.v1";

fn tagged_sha3_384(tag: &str, bytes: &[u8]) -> Digest {
    Digest(
        hash_bytes(tag, bytes)
            .try_into()
            .expect("SHA3-384 output width"),
    )
}

pub fn empty_ready_list_root() -> Digest {
    tagged_sha3_384(FASTPAY_READY_LIST_TAG, &[0u8])
}

pub fn empty_end_list_root() -> Digest {
    tagged_sha3_384(FASTPAY_END_LIST_TAG, &[0u8])
}

pub fn empty_certificate_contents_root() -> Digest {
    tagged_sha3_384(FASTPAY_CONTENTS_TAG, &[0u8, 0u8])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HandoverError {
    InvalidCommittee,
    MissingCommittee { height: u64 },
    InvalidPayload(Error),
    NonEmptyHandoverBlock,
    WrongNextCommitteeRoot,
    WrongFastPayFlags,
    WrongCobaltRunningFlag,
    WrongCobaltDigest,
    WrongBlockHeight,
    WrongX,
    WrongZ,
    WrongEpochStep,
    WrongSigningDomain,
    MissingClockRoot,
    WrongSigningEpoch,
    WrongSigningCommitteeRoot,
    WrongBlockId,
    WrongVoteHeight,
    WrongVotePhase,
    WrongSchemeTag,
    UnknownSigner,
    DuplicateSigner,
    InvalidSignature,
    InsufficientVotes { have: usize, need: usize },
}

impl std::fmt::Display for HandoverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Cobalt handover: {self:?}")
    }
}

impl std::error::Error for HandoverError {}

/// Committee member entry in FastPay / Cobalt handover (`chain-state-v1.md` Appendix A).
/// `member_id` is the former ID (`SHA3-256(ledger_name)`) before C's incoming
/// committee and the Cobalt ID (`SHA3-256(cobalt_pk)`) from Block C's incoming
/// committee onward (`COB-21 (4)-(5), (9)`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitteeMember {
    pub member_id: [u8; 32],
    pub ledger_name: String,
    pub block_key: Box<PublicKey>,
    pub bridge_key: BridgeKey,
}

impl CommitteeMember {
    pub fn with_former_id(
        ledger_name: String,
        block_key: PublicKey,
        bridge_key: BridgeKey,
    ) -> Self {
        let member_id = sha3_256_bytes(ledger_name.as_bytes());
        Self {
            member_id,
            ledger_name,
            block_key: Box::new(block_key),
            bridge_key,
        }
    }

    pub fn with_cobalt_id(
        cobalt_id: ValidatorId,
        ledger_name: String,
        block_key: PublicKey,
        bridge_key: BridgeKey,
    ) -> Self {
        Self {
            member_id: cobalt_id.0,
            ledger_name,
            block_key: Box::new(block_key),
            bridge_key,
        }
    }

    pub fn former_id(&self) -> [u8; 32] {
        sha3_256_bytes(self.ledger_name.as_bytes())
    }

    pub fn to_governance_member(&self) -> GovernanceMember {
        GovernanceMember {
            former_id: self.former_id(),
            ledger_name: self.ledger_name.clone(),
            block_key: self.block_key.clone(),
            bridge_key: self.bridge_key,
        }
    }
}

/// FastPay committee encoding (`postfiat.fastpay.committee.v2`) with both
/// block (2,592 bytes) and bridge (64 bytes) keys per member (`chain-state-v1.md` Appendix A).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitteeInfo {
    pub chain: Chain,
    pub epoch: u64,
    /// Members sorted strictly by `member_id`.
    pub members: Vec<CommitteeMember>,
    pub settings_digest: Digest,
}

impl CommitteeInfo {
    pub fn new(
        chain: Chain,
        epoch: u64,
        mut members: Vec<CommitteeMember>,
        settings_digest: Digest,
    ) -> Result<Self, HandoverError> {
        members.sort_by_key(|m| m.member_id);
        let committee = Self {
            chain,
            epoch,
            members,
            settings_digest,
        };
        committee.validate()?;
        Ok(committee)
    }

    pub fn validate(&self) -> Result<(), HandoverError> {
        if self.members.is_empty() || self.members.len() > 255 {
            return Err(HandoverError::InvalidCommittee);
        }
        if !self
            .members
            .windows(2)
            .all(|w| w[0].member_id < w[1].member_id)
        {
            return Err(HandoverError::InvalidCommittee);
        }
        let mut block_keys = BTreeSet::new();
        let mut bridge_keys = BTreeSet::new();
        for m in &self.members {
            validate_block_key(m.block_key.as_ref())
                .map_err(|_| HandoverError::InvalidCommittee)?;
            validate_bridge_key(&m.bridge_key).map_err(|_| HandoverError::InvalidCommittee)?;
            if !block_keys.insert(m.block_key.as_ref()) || !bridge_keys.insert(&m.bridge_key) {
                return Err(HandoverError::InvalidCommittee);
            }
        }
        Ok(())
    }

    /// FastPay quorum `q = floor(2n / 3) + 1` (BLK-3 "Who signs").
    pub fn quorum(&self) -> usize {
        (2 * self.members.len()) / 3 + 1
    }

    /// Canonical FastPay Appendix A committee bytes (with 64-byte bridge key).
    pub fn encode(&self) -> Result<Vec<u8>, HandoverError> {
        self.validate()?;
        let mut out = self.chain.encode();
        out.extend_from_slice(&self.epoch.to_be_bytes());
        out.push(self.members.len() as u8);
        for m in &self.members {
            out.extend_from_slice(&m.member_id);
            out.extend_from_slice(m.block_key.as_ref());
            out.extend_from_slice(&m.bridge_key);
        }
        out.extend_from_slice(&self.settings_digest.0);
        Ok(out)
    }

    pub fn root(&self) -> Result<Digest, HandoverError> {
        Ok(tagged_sha3_384(FASTPAY_COMMITTEE_TAG, &self.encode()?))
    }

    /// COB-21 (4): assign Cobalt IDs (`SHA3-256(cobalt_pk)`) to members of this
    /// committee (re-sorting by rising Cobalt ID so the root commits to them).
    pub fn with_cobalt_ids(
        &self,
        former_to_cobalt: &[([u8; 32], ValidatorId)],
    ) -> Result<Self, HandoverError> {
        if former_to_cobalt.len() != self.members.len() {
            return Err(HandoverError::InvalidCommittee);
        }
        let mut map = BTreeMap::new();
        for &(former, cobalt) in former_to_cobalt {
            if map.insert(former, cobalt).is_some() {
                return Err(HandoverError::InvalidCommittee);
            }
        }
        let mut members = Vec::with_capacity(self.members.len());
        for m in &self.members {
            let cid = map
                .get(&m.former_id())
                .ok_or(HandoverError::InvalidCommittee)?;
            members.push(CommitteeMember {
                member_id: cid.0,
                ledger_name: m.ledger_name.clone(),
                block_key: m.block_key.clone(),
                bridge_key: m.bridge_key,
            });
        }
        Self::new(
            self.chain.clone(),
            self.epoch,
            members,
            self.settings_digest,
        )
    }

    /// COB-21 (4): restore former IDs (`SHA3-256(ledger_name)`) when a committee
    /// change discards a pre-Cobalt start approval.
    pub fn with_former_ids(&self) -> Result<Self, HandoverError> {
        let members = self
            .members
            .iter()
            .map(|m| CommitteeMember {
                member_id: m.former_id(),
                ledger_name: m.ledger_name.clone(),
                block_key: m.block_key.clone(),
                bridge_key: m.bridge_key,
            })
            .collect();
        Self::new(
            self.chain.clone(),
            self.epoch,
            members,
            self.settings_digest,
        )
    }

    pub fn member_by_id(&self, id: &[u8; 32]) -> Option<&CommitteeMember> {
        self.members
            .binary_search_by_key(id, |m| m.member_id)
            .ok()
            .map(|idx| &self.members[idx])
    }
}

/// Candidate committee state exposed by the FastPay handover boundary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextCommitteeInfo {
    /// Which committee slot is still open to governance changes (`Next` while
    /// open, `Deferred` once closing has frozen `Next`).
    pub open_target: CommitteeTarget,
    /// The incoming committee that will take office at the next handover.
    pub incoming: CommitteeInfo,
    /// True once Ready quorum has started closing the current epoch.
    pub closing: bool,
}

/// Small FastPay handover interface required by Cobalt STEP 7B (Issue #925):
/// - epoch and committee at a height
/// - next committee (and closing state) at a height
/// - "this block is H" (closing height)
/// - "this block is H + 1" (handover height)
pub trait FastPayHandover {
    /// Epoch number and signing committee authorized at `height`.
    /// At `H` and `H + 1`, this is the outgoing epoch and committee.
    /// At `H + 2`, this is the incoming epoch and committee.
    fn epoch_and_committee_at(&self, height: u64) -> Option<(u64, CommitteeInfo)>;

    /// Next committee (incoming candidate and whether the current epoch is closing
    /// as of `height`, after processing `height`'s Ready/End words). Taking `height`
    /// ensures live execution and historical replay agree identically.
    fn next_committee_at(&self, height: u64) -> Option<NextCommitteeInfo>;

    /// True if `height` is the closing height `H` (where End reaches quorum).
    fn is_closing_height(&self, height: u64) -> bool;

    /// True if `height` is the handover height `H + 1` (empty block; outgoing
    /// committee signs and header names the incoming committee root for `H + 2`).
    fn is_handover_height(&self, height: u64) -> bool;
}

/// Derive the `FastPayPhase` at `height` from the handover interface (`COB-17 (5)`).
pub fn phase_at_height(handover: &dyn FastPayHandover, height: u64) -> FastPayPhase {
    if handover.is_handover_height(height) {
        FastPayPhase::Handover
    } else if handover.is_closing_height(height) {
        FastPayPhase::Closing
    } else if let (Some((signing_epoch, _)), Some(next)) = (
        handover.epoch_and_committee_at(height),
        handover.next_committee_at(height),
    ) {
        if next.closing && Some(next.incoming.epoch) == signing_epoch.checked_add(1) {
            FastPayPhase::Closing
        } else {
            FastPayPhase::Open
        }
    } else {
        FastPayPhase::Open
    }
}

/// Expected `next_committee_root` in the BLK-3 payload at `height`:
/// - At `H + 1` (handover): incoming committee root for `H + 2` (and verifies epoch step `+ 1`).
/// - Otherwise (including `H`): the running committee root signing `height`.
pub fn expected_next_committee_root(
    handover: &dyn FastPayHandover,
    height: u64,
) -> Result<Digest, HandoverError> {
    let (signing_epoch, running) = handover
        .epoch_and_committee_at(height)
        .ok_or(HandoverError::MissingCommittee { height })?;
    if running.epoch != signing_epoch {
        return Err(HandoverError::WrongEpochStep);
    }
    if handover.is_handover_height(height) {
        let next_height = height
            .checked_add(1)
            .ok_or(HandoverError::MissingCommittee { height })?;
        let (incoming_epoch, incoming) = handover.epoch_and_committee_at(next_height).ok_or(
            HandoverError::MissingCommittee {
                height: next_height,
            },
        )?;
        if Some(incoming_epoch) != signing_epoch.checked_add(1) || incoming.epoch != incoming_epoch
        {
            return Err(HandoverError::WrongEpochStep);
        }
        incoming.root()
    } else {
        running.root()
    }
}

/// COB-21 (5): at Block C, carry each running member's last FPAY-4 quote from
/// its former ID to its Cobalt ID and leave all other entries unchanged.
pub fn carry_over_fpay4_quotes(
    quotes: &mut BTreeMap<[u8; 32], u64>,
    former_to_cobalt: &[([u8; 32], ValidatorId)],
) {
    let mut moved = Vec::new();
    for &(former, cobalt) in former_to_cobalt {
        if let Some(quote) = quotes.remove(&former) {
            moved.push((cobalt.0, quote));
        }
    }
    for (cobalt, quote) in moved {
        quotes.insert(cobalt, quote);
    }
}

/// COB-17 (4): a signature kind that a rule switch retires is retired at the
/// height of the block in which the switch takes effect.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SignatureKindRetirements {
    /// Map from rule-switch name to the owner signature kind it retires.
    pub switch_to_kind: BTreeMap<String, u8>,
    /// Recorded retirement height per retired signature kind.
    pub retirement_heights: BTreeMap<u8, u64>,
}

impl SignatureKindRetirements {
    pub fn record_block_effects(
        &mut self,
        block_height: u64,
        effects: &AppliedBlockEffects,
    ) -> Vec<(u8, u64)> {
        let mut newly_retired = Vec::new();
        for entry in &effects.rule_switches_at_start {
            if let AmendmentBody::RuleSwitch {
                name,
                enabled: true,
            } = &entry.amendment.body
            {
                if let Some(&kind) = self.switch_to_kind.get(name) {
                    if let std::collections::btree_map::Entry::Vacant(slot) =
                        self.retirement_heights.entry(kind)
                    {
                        slot.insert(block_height);
                        newly_retired.push((kind, block_height));
                    }
                }
            }
        }
        newly_retired
    }
}

/// BLK-3 307-byte binary payload fields covered by `payload_hash`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blk3PayloadInputs {
    pub next_committee_root: Digest,
    pub fastpay_running: bool,
    pub cobalt_running: bool,
    /// 0 = no attempt, 1 = opened, 2 = lapsed (FPAY-33).
    pub fastpay_start_result: u8,
    pub x_ms: u64,
    pub z_ms: u64,
    pub ready_root: Digest,
    pub end_root: Digest,
    pub certificate_contents_root: Digest,
    /// 48 zero bytes before C; start content digest at C;
    /// `postfiat.cobalt.amendments.v2` digest of the amendment list after C.
    pub cobalt_digest: Digest,
    pub other_transactions_root: Digest,
}

impl Blk3PayloadInputs {
    /// Assemble the exact 307 binary payload bytes (`BLK-3`).
    pub fn encode_bytes(&self) -> [u8; 307] {
        let mut out = [0u8; 307];
        out[0..48].copy_from_slice(&self.next_committee_root.0);
        out[48] = u8::from(self.fastpay_running);
        out[49] = u8::from(self.cobalt_running);
        out[50] = self.fastpay_start_result;
        out[51..59].copy_from_slice(&self.x_ms.to_be_bytes());
        out[59..67].copy_from_slice(&self.z_ms.to_be_bytes());
        out[67..115].copy_from_slice(&self.ready_root.0);
        out[115..163].copy_from_slice(&self.end_root.0);
        out[163..211].copy_from_slice(&self.certificate_contents_root.0);
        out[211..259].copy_from_slice(&self.cobalt_digest.0);
        out[259..307].copy_from_slice(&self.other_transactions_root.0);
        out
    }

    /// `SHA3-384("postfiat.fastpay.payload.v2\0" || 307 bytes)`.
    pub fn payload_hash(&self) -> Digest {
        tagged_sha3_384(FASTPAY_PAYLOAD_TAG, &self.encode_bytes())
    }
}

/// BLK-3 signing domain fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blk3SigningDomain {
    pub chain_id: String,
    pub genesis_hash: [u8; 48],
    pub protocol_version: u32,
    pub committee_epoch: u64,
    pub committee_root: Digest,
}

/// BLK-3 block header fields (FastPay era).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blk3Header {
    pub domain: Blk3SigningDomain,
    pub height: u64,
    pub parent_block_id: Digest,
    pub payload_hash: Digest,
    pub state_root: Digest,
    pub bridge_exit_root: Option<Digest>,
    pub pftl_uniswap_receipt_root: Option<Digest>,
    pub external_lane_export_root: Option<Digest>,
    pub time_and_late_votes_root: Option<Digest>,
}

fn push_text_field(out: &mut String, name: &str, value: &str) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "{name}={}:{value}", value.len());
}

fn push_num_field(out: &mut String, name: &str, value: u64) {
    use std::fmt::Write as _;
    let _ = writeln!(out, "{name}={value}");
}

fn push_digest_field(out: &mut String, name: &str, digest: &[u8; 48]) {
    let hex = bytes_to_hex(digest);
    push_text_field(out, name, &hex);
}

impl Blk3SigningDomain {
    fn write_fields(&self, out: &mut String) {
        push_text_field(out, "domain.schema", CONSENSUS_DOMAIN_SCHEMA);
        push_text_field(out, "domain.chain_id", &self.chain_id);
        push_digest_field(out, "domain.genesis_hash", &self.genesis_hash);
        push_num_field(
            out,
            "domain.protocol_version",
            u64::from(self.protocol_version),
        );
        push_num_field(out, "domain.committee_epoch", self.committee_epoch);
        push_digest_field(out, "domain.committee_root", &self.committee_root.0);
    }
}

impl Blk3Header {
    /// Consensus encoding of the ordered header fields (`BLK-3`).
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = String::new();
        self.domain.write_fields(&mut out);
        push_num_field(&mut out, "height", self.height);
        push_digest_field(&mut out, "parent_block_id", &self.parent_block_id.0);
        push_digest_field(&mut out, "payload_hash", &self.payload_hash.0);
        push_digest_field(&mut out, "state_root", &self.state_root.0);
        if let Some(d) = &self.bridge_exit_root {
            push_digest_field(&mut out, "bridge_exit_root", &d.0);
        }
        if let Some(d) = &self.pftl_uniswap_receipt_root {
            push_digest_field(&mut out, "pftl_uniswap_receipt_root", &d.0);
        }
        if let Some(d) = &self.external_lane_export_root {
            push_digest_field(&mut out, "external_lane_export_root", &d.0);
        }
        if let Some(d) = &self.time_and_late_votes_root {
            push_digest_field(&mut out, "time_and_late_votes_root", &d.0);
        }
        out.into_bytes()
    }

    /// FastPay-era block ID (`postfiat.consensus.block-id.fastpay.v2`).
    pub fn fastpay_block_id(&self) -> Digest {
        tagged_sha3_384(FASTPAY_BLOCK_ID_TAG, &self.canonical_bytes())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blk3VotePhase {
    Prepare,
    Precommit,
}

impl Blk3VotePhase {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prepare => "prepare",
            Self::Precommit => "precommit",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blk3Vote {
    pub view: u64,
    pub phase: Blk3VotePhase,
    /// Former ID (`F + 1..=C`) or Cobalt ID (`C + 1..`).
    pub validator_id: [u8; 32],
    /// Raw signature scheme tag (`0x02` for ML-DSA-87 at and after F).
    pub scheme_tag: u8,
    pub signature: Vec<u8>,
}

impl Blk3Vote {
    /// Exact BLK-3 consensus vote signing bytes (with trailing raw scheme byte `0x02`).
    pub fn signing_bytes(
        header: &Blk3Header,
        block_id: Digest,
        view: u64,
        phase: Blk3VotePhase,
        validator_id: &[u8; 32],
        scheme_tag: u8,
    ) -> Vec<u8> {
        let mut out = String::new();
        push_text_field(&mut out, "schema", CONSENSUS_VOTE_SCHEMA);
        header.domain.write_fields(&mut out);
        push_num_field(&mut out, "round.height", header.height);
        push_num_field(&mut out, "round.view", view);
        push_text_field(&mut out, "phase", phase.as_str());
        push_num_field(&mut out, "block.present", 1);
        push_num_field(&mut out, "block.height", header.height);
        push_digest_field(&mut out, "block.block_id", &block_id.0);
        push_digest_field(&mut out, "block.parent_block_id", &header.parent_block_id.0);
        push_digest_field(&mut out, "block.payload_hash", &header.payload_hash.0);
        push_digest_field(&mut out, "block.state_root", &header.state_root.0);
        if let Some(d) = &header.bridge_exit_root {
            push_digest_field(&mut out, "block.bridge_exit_root", &d.0);
        }
        if let Some(d) = &header.pftl_uniswap_receipt_root {
            push_digest_field(&mut out, "block.pftl_uniswap_receipt_root", &d.0);
        }
        if let Some(d) = &header.external_lane_export_root {
            push_digest_field(&mut out, "block.external_lane_export_root", &d.0);
        }
        if let Some(d) = &header.time_and_late_votes_root {
            push_digest_field(&mut out, "block.time_and_late_votes_root", &d.0);
        }
        let id_hex = bytes_to_hex(validator_id);
        push_text_field(&mut out, "validator", &id_hex);
        let mut bytes = out.into_bytes();
        if scheme_tag != 0x01 {
            bytes.push(scheme_tag);
        }
        bytes
    }

    pub fn verify_finality_quorum(
        handover: &dyn FastPayHandover,
        header: &Blk3Header,
        expected_epoch: u64,
        view: u64,
        votes: &[Blk3Vote],
    ) -> Result<Digest, HandoverError> {
        if header.height == 0 {
            return Err(HandoverError::WrongBlockHeight);
        }
        let (handover_epoch, committee) = handover.epoch_and_committee_at(header.height).ok_or(
            HandoverError::MissingCommittee {
                height: header.height,
            },
        )?;
        if handover_epoch != expected_epoch
            || committee.epoch != expected_epoch
            || header.domain.committee_epoch != expected_epoch
        {
            return Err(HandoverError::WrongSigningEpoch);
        }
        if header.domain.chain_id != committee.chain.chain_id()
            || header.domain.genesis_hash != committee.chain.genesis_hash
            || header.domain.protocol_version != committee.chain.protocol_version
        {
            return Err(HandoverError::WrongSigningDomain);
        }
        if header.time_and_late_votes_root.is_none() {
            return Err(HandoverError::MissingClockRoot);
        }
        let expected_root = committee.root()?;
        if header.domain.committee_root != expected_root {
            return Err(HandoverError::WrongSigningCommitteeRoot);
        }
        // Cheap checks on quorum, vote fields, duplicates and membership BEFORE any ML-DSA verify.
        let need = committee.quorum();
        if votes.len() < need {
            return Err(HandoverError::InsufficientVotes {
                have: votes.len(),
                need,
            });
        }
        let mut seen = BTreeSet::new();
        let mut resolved = Vec::with_capacity(votes.len());
        for vote in votes {
            if vote.view != view {
                return Err(HandoverError::WrongVoteHeight);
            }
            if vote.phase != Blk3VotePhase::Precommit {
                return Err(HandoverError::WrongVotePhase);
            }
            if vote.scheme_tag != ML_DSA_87_SCHEME_TAG {
                return Err(HandoverError::WrongSchemeTag);
            }
            if vote.signature.len() != ML_DSA_87_SIGNATURE_BYTES {
                return Err(HandoverError::InvalidSignature);
            }
            if !seen.insert(vote.validator_id) {
                return Err(HandoverError::DuplicateSigner);
            }
            let member = committee
                .member_by_id(&vote.validator_id)
                .ok_or(HandoverError::UnknownSigner)?;
            resolved.push((member, vote));
        }
        let block_id = header.fastpay_block_id();
        for (member, vote) in resolved {
            let signing = Self::signing_bytes(
                header,
                block_id,
                vote.view,
                vote.phase,
                &vote.validator_id,
                vote.scheme_tag,
            );
            signature::verify(
                MlDsa87,
                member.block_key.as_ref(),
                CONSENSUS_VOTE_CONTEXT,
                &signing,
                &vote.signature,
            )
            .map_err(|_| HandoverError::InvalidSignature)?;
        }
        Ok(block_id)
    }
}

/// What Cobalt content a block at `height` carries in `BLK-3` / `BLK-8`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CobaltBlockPayload<'a> {
    /// Before Block C: `cobalt_running = 0`, `z_ms = 0`, `cobalt_digest = [0; 48]`.
    BeforeCobalt,
    /// Block C itself (handover `H + 1` installing Cobalt): binds `height`, `x_ms`,
    /// `z_ms = floor((X_C - W) / 15_000) * 15_000`, `W + D < X_C`, and `start_digest`.
    StartBlockC(&'a BlockCInstallation),
    /// After Block C: binds `height == start_height + block.height` (matching
    /// `BlockReplayState`'s 1-based post-C heights), `x_ms`, 15 s grid and
    /// `[Z + W, Z + W + D]` bounds of `z_ms`, and `postfiat.cobalt.amendments.v2`
    /// digest of `listed`.
    AfterCobalt {
        block: &'a CobaltBlock,
        /// Height of Block C (`cobalt.state.active.start_height`).
        start_height: u64,
        w_ms: u64,
        d_ms: u64,
    },
}

/// Summary returned by `validate_blk3_blk8_block` for a block at `height`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blk8ValidationSummary {
    pub signing_epoch: u64,
    pub phase: FastPayPhase,
    /// Epoch in which end-of-block committee & FastPay setting changes take effect (`COB-17 (5)`).
    pub target_epoch_for_end_changes: Option<u64>,
    pub payload_hash: Digest,
}

fn floor_step(x: u64) -> u64 {
    x - x % STEP
}

/// Verify BLK-1 / BLK-3 / BLK-8 / COB-17 (5)-(6) / COB-21 (5) header and
/// handover invariants against the small `FastPayHandover` interface:
/// - At `H` (closing): outgoing epoch signs, `next_committee_root` stays outgoing,
///   end-of-block changes target `epoch + 2`.
/// - At `H + 1` (handover): empty block (empty Ready, End, certificate lists,
///   no non-heartbeat transactions, and heartbeat `other_transactions_root`),
///   outgoing epoch still signs, `next_committee_root` names incoming epoch
///   `epoch + 1`, end-of-block changes target `epoch + 2`.
/// - At `H + 2`: incoming epoch `epoch + 1` signs.
pub fn validate_blk3_blk8_block(
    handover: &dyn FastPayHandover,
    height: u64,
    payload: &Blk3PayloadInputs,
    cobalt: CobaltBlockPayload<'_>,
    has_other_transactions: bool,
    hash_alg: GovernanceHashAlgorithm,
) -> Result<Blk8ValidationSummary, HandoverError> {
    if height == 0 {
        return Err(HandoverError::WrongBlockHeight);
    }
    let (signing_epoch, running_committee) = handover
        .epoch_and_committee_at(height)
        .ok_or(HandoverError::MissingCommittee { height })?;
    if running_committee.epoch != signing_epoch {
        return Err(HandoverError::WrongEpochStep);
    }
    if let Some(next) = handover.next_committee_at(height) {
        if Some(next.incoming.epoch) != signing_epoch.checked_add(1) {
            return Err(HandoverError::WrongEpochStep);
        }
    }
    let expected_next_root = expected_next_committee_root(handover, height)?;
    if payload.next_committee_root != expected_next_root {
        return Err(HandoverError::WrongNextCommitteeRoot);
    }
    if !payload.fastpay_running || payload.fastpay_start_result != 0 {
        return Err(HandoverError::WrongFastPayFlags);
    }

    let is_handover = handover.is_handover_height(height);
    if is_handover
        && (has_other_transactions
            || payload.ready_root != empty_ready_list_root()
            || payload.end_root != empty_end_list_root()
            || payload.certificate_contents_root != empty_certificate_contents_root()
            || payload.other_transactions_root
                != heartbeat_other_transactions_root(&running_committee.chain, height, hash_alg))
    {
        return Err(HandoverError::NonEmptyHandoverBlock);
    }

    match cobalt {
        CobaltBlockPayload::BeforeCobalt => {
            if payload.cobalt_running {
                return Err(HandoverError::WrongCobaltRunningFlag);
            }
            if payload.z_ms != 0 {
                return Err(HandoverError::WrongZ);
            }
            if payload.cobalt_digest != Digest([0u8; 48]) {
                return Err(HandoverError::WrongCobaltDigest);
            }
        }
        CobaltBlockPayload::StartBlockC(inst) => {
            if !is_handover || !payload.cobalt_running {
                return Err(HandoverError::WrongCobaltRunningFlag);
            }
            if inst.height() != height {
                return Err(HandoverError::WrongBlockHeight);
            }
            if payload.x_ms != inst.x_ms() {
                return Err(HandoverError::WrongX);
            }
            let w_ms = inst.content().w_ms;
            let d_ms = inst.content().d_ms;
            if w_ms.checked_add(d_ms).is_none_or(|sum| sum >= payload.x_ms) {
                return Err(HandoverError::WrongZ);
            }
            let expected_z = floor_step(payload.x_ms - w_ms);
            if payload.z_ms != inst.z_ms()
                || payload.z_ms != expected_z
                || !payload.z_ms.is_multiple_of(STEP)
            {
                return Err(HandoverError::WrongZ);
            }
            if payload.cobalt_digest != inst.start_digest() {
                return Err(HandoverError::WrongCobaltDigest);
            }
        }
        CobaltBlockPayload::AfterCobalt {
            block,
            start_height,
            w_ms,
            d_ms,
        } => {
            if !payload.cobalt_running {
                return Err(HandoverError::WrongCobaltRunningFlag);
            }
            if block.height == 0 || start_height.checked_add(block.height) != Some(height) {
                return Err(HandoverError::WrongBlockHeight);
            }
            if payload.x_ms != block.x_ms {
                return Err(HandoverError::WrongX);
            }
            if payload.z_ms != block.fields.z_ms || !payload.z_ms.is_multiple_of(STEP) {
                return Err(HandoverError::WrongZ);
            }
            let earliest = u128::from(payload.z_ms) + u128::from(w_ms);
            let latest = earliest + u128::from(d_ms);
            if u128::from(payload.x_ms) < earliest || u128::from(payload.x_ms) > latest {
                return Err(HandoverError::WrongZ);
            }
            let expected_digest = amendment_list_digest(&block.fields.listed)
                .map_err(HandoverError::InvalidPayload)?;
            if payload.cobalt_digest != expected_digest {
                return Err(HandoverError::WrongCobaltDigest);
            }
        }
    }

    let phase = phase_at_height(handover, height);
    Ok(Blk8ValidationSummary {
        signing_epoch,
        phase,
        target_epoch_for_end_changes: phase.epoch_for_end_changes(signing_epoch),
        payload_hash: payload.payload_hash(),
    })
}

/// Helper computing the BLK-3 heartbeat `other_transactions_root` for an empty
/// block under the chain's selected root hash (`SHA3-384` or `SHA-384`), matching
/// the `block-rules-v1.md` height-11 example.
pub fn heartbeat_other_transactions_root(
    chain: &Chain,
    height: u64,
    hash_alg: GovernanceHashAlgorithm,
) -> Digest {
    let genesis_hex = bytes_to_hex(&chain.genesis_hash);
    let mut chain_id_json = String::new();
    escape_json_str(chain.chain_id(), &mut chain_id_json);
    let hb_payload_json = format!(
        "[{chain_id_json},\"{genesis_hex}\",{},\"heartbeat\",{height}]",
        chain.protocol_version,
    );
    let hb_payload_hash = tagged_sha3_384(
        "postfiat.mempool.heartbeat.payload.v1",
        hb_payload_json.as_bytes(),
    );
    let hb_batch_input = format!("{}:0", bytes_to_hex(&hb_payload_hash.0));
    let batch_id = tagged_sha3_384(
        "postfiat.mempool.heartbeat.batch.v1",
        hb_batch_input.as_bytes(),
    );
    let batch_id_hex = bytes_to_hex(&batch_id.0);
    let inner_json = format!(
        "{{\"batch_id\":\"{batch_id_hex}\",\"transactions\":[],\"heartbeat_height\":{height}}}",
    );
    let mut inner_escaped = String::new();
    escape_json_str(&inner_json, &mut inner_escaped);
    let archive_json = format!(
        "[{chain_id_json},\"{genesis_hex}\",{},\"transparent\",\"{batch_id_hex}\",{inner_escaped}]",
        chain.protocol_version,
    );
    let archive_hash =
        tagged_sha3_384("postfiat.batch_archive_payload.v1", archive_json.as_bytes());
    let finality_input = format!(
        "{FINALITY_PAYLOAD_PREFIX}[\"{}\",[],[]]",
        bytes_to_hex(&archive_hash.0)
    );
    Digest(hash_alg.digest(finality_input.as_bytes()))
}

/// SHA3-384 convenience wrapper for `heartbeat_other_transactions_root`.
pub fn heartbeat_other_transactions_root_sha3_384(chain: &Chain, height: u64) -> Digest {
    heartbeat_other_transactions_root(chain, height, GovernanceHashAlgorithm::Sha3_384)
}
