//! The signer's own FastSwap (FastLane) record, in the same append-only
//! `lanes.wal` as FastPay, written and synced before a signature.
//!
//! It mirrors the rules the node's FastSwap store enforces before it signs
//! (`apply_record` in `crates/storage/src/fastswap_store.rs`, and
//! `FastSwapValidatorServiceV1` in `crates/node/src/fastswap_service.rs`),
//! per signing key and committee epoch:
//!
//! - **Round-zero prepare** (precommit vote, round 0, confirm): one effects
//!   digest per swap (`swap id digest conflict`); each consumed object
//!   version is reserved by one swap (`input already reserved`), and is
//!   released when that swap is signed cancelled (`ApplyCancel`) or
//!   superseded (`SupersedePartial`: an effects vote of another swap that
//!   consumed one of its objects releases all of them, as the node's
//!   catch-up does); no round-zero prepare after a precommit vote above
//!   round 0, a new-round vote, a cancel or a supersede (`round-zero prepare
//!   is forbidden after recovery or terminal state`).
//! - **Precommit vote, round r > 0**: after a prepare of the same swap and
//!   effects, not superseded, and r above every precommit round signed for the
//!   swap (`duplicate or stale precommit vote`).
//! - **Commit vote (decision lock)**: after a prepare of the same effects, not
//!   superseded; r not below the highest precommit round (`stale decision lock
//!   round`); not below the lock, and at the lock's round only with its
//!   decision (`conflicting decision lock`). Raises the highest precommit round
//!   to at least r, matching `FastSwapWalRecordV1::DecisionLock`.
//! - **New-round vote**: the target is above the last target signed and
//!   above every precommit round (`invalid new-round advance`; the node
//!   steps by one, the signer allows a skip, which signs nothing twice), and
//!   its claims about this validator may not understate what the key
//!   signed: highest voted round, lock round and value, and terminal
//!   decision. For the last target only the identical vote is signed again.
//!   None for a superseded swap.
//! - **Effects and cancel-apply votes**: one terminal answer per swap
//!   (confirm with one effects and receipt digest, or cancel); confirm after
//!   cancel or cancel after confirm is refused (`confirm after cancel
//!   tombstone`), and a superseded swap cannot receive an effects vote. An
//!   effects vote carries its effects; their consumed objects are held by this
//!   swap from then on, and an already-confirmed swap's consumed objects can
//!   never be superseded.
//! - **Exit vote**: one effects digest per exit; its consumed object versions
//!   may hold no other swap's or exit's reservation (`exit and swap
//!   reservation are mutually exclusive`).
//! - **Checkpoint vote** (the node has no rule; it signs its current state):
//!   per previous checkpoint, the WAL sequence never goes back, and one
//!   checkpoint per sequence; none below the WAL sequence of the node's
//!   export (every checkpoint signed before a move is at or below it).
//! - **Control vote** (`fastswap-control-vote-sign`): one action per
//!   (committee epoch, kind, target), as the command's own record.
//!
//! Swap and exit marks are keyed by swap (exit) id alone, not by committee
//! epoch: the id commits to the intent, whose domain names the epoch, so an
//! honest node never signs one id under two epochs, and a caller cannot open
//! a second set of marks for one swap by naming another epoch.
//!
//! The signer cannot read rounds or inputs from the bytes alone, so the
//! request carries the typed message (`FastSwapSigningPayloadV1`); the signer
//! encodes it again and refuses unless the bytes match.

use super::fastpay::{key_tag, Entries, FastPayLedger, MAX_ENTRIES_PER_REQUEST};
use super::*;
use postfiat_types::{
    FastLaneCheckpointVoteV1, FastLaneControlActionV1, FastLaneControlVoteV1,
    FastLaneExitEffectsV1, FastLaneExitVoteV1, FastSwapCommitteeDomainV1, FastSwapDecisionV1,
    FastSwapEffectsV1, FastSwapNewRoundVoteV1, FastSwapPhaseV1, FastSwapVoteV1,
};

pub(crate) fn is_fastswap_context(context: &[u8]) -> bool {
    [
        postfiat_types::FASTSWAP_VOTE_CONTEXT_V1,
        postfiat_types::FASTLANE_EXIT_VOTE_CONTEXT_V1,
        postfiat_types::FASTLANE_CHECKPOINT_CONTEXT_V1,
        postfiat_types::FASTLANE_CONTROL_CONTEXT_V1,
    ]
    .contains(&context)
}

/// The typed message a FastSwap signature request carries
/// (`ValidatorSignerRequest::payload_json`). Signatures are empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FastSwapSigningPayloadV1 {
    /// A precommit, commit, effects or cancel-apply vote. A round-zero
    /// prepare carries the effects, whose consumed objects it reserves.
    Vote {
        vote: FastSwapVoteV1,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effects: Option<FastSwapEffectsV1>,
    },
    NewRound {
        vote: FastSwapNewRoundVoteV1,
    },
    Exit {
        vote: FastLaneExitVoteV1,
        effects: FastLaneExitEffectsV1,
    },
    Checkpoint {
        vote: FastLaneCheckpointVoteV1,
    },
    Control {
        vote: FastLaneControlVoteV1,
        action: FastLaneControlActionV1,
    },
}

/// A node's FastSwap state as the signer imports it at initialization
/// (`postfiat-node fastswap-signer-export`, then
/// `validator-signer-serve --initialize-state --import-fastswap-state FILE`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastSwapSignerExportV1 {
    pub schema: String,
    pub validator_id: String,
    pub committee_epoch: u64,
    pub swaps: Vec<FastSwapSignerExportSwapV1>,
    /// `(object id hex, version, holder)`, holder `swap:<epoch>:<swap id>`.
    pub reservations: Vec<(String, u64, String)>,
    /// `(committee epoch, kind, target, action digest hex)`.
    pub controls: Vec<(u64, String, u64, String)>,
    /// `(exit id hex, effects digest hex)` of every exit the node applied;
    /// their objects are in `reservations` with holder `exit:<epoch>:<id>`.
    #[serde(default)]
    pub exits: Vec<(String, String)>,
    /// The node's highest FastLane WAL sequence at the export: the node
    /// signs a checkpoint of its current state, so every checkpoint it
    /// signed before the move is at or below it, and the signer refuses any
    /// checkpoint below it under `committee_epoch`.
    #[serde(default)]
    pub checkpoint_floor: Option<u64>,
}

pub const FASTSWAP_SIGNER_EXPORT_SCHEMA_V1: &str = "postfiat-fastswap-signer-export-v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FastSwapSignerExportSwapV1 {
    pub swap_id: String,
    pub effects_digest: String,
    pub highest_precommit_round: u64,
    pub highest_new_round_vote: u64,
    pub lock: Option<(u64, String)>,
    /// `confirm|<effects>|<receipt>` or `cancel`.
    pub terminal: Option<String>,
    /// True when the swap's partial state was superseded by another confirmed
    /// swap (`FastSwapLocalStatusV1::Superseded`).
    #[serde(default)]
    pub superseded: bool,
}

fn hex48(bytes: &[u8; 48]) -> String {
    bytes_to_hex(bytes)
}

fn decision_name(decision: FastSwapDecisionV1) -> &'static str {
    match decision {
        FastSwapDecisionV1::Confirm => "confirm",
        FastSwapDecisionV1::Cancel => "cancel",
    }
}

fn same_bytes(
    encoded: Result<Vec<u8>, postfiat_types::FastSwapCodecError>,
    message: &[u8],
) -> io::Result<()> {
    let encoded = encoded.map_err(|error| malformed(format!("{error:?}")))?;
    if encoded != message {
        return Err(malformed(
            "the payload does not encode to the message to be signed",
        ));
    }
    Ok(())
}

fn codec<T>(value: Result<T, postfiat_types::FastSwapCodecError>) -> io::Result<T> {
    value.map_err(|error| malformed(format!("{error:?}")))
}

/// Pending reads and writes over the record for one request.
struct Marks<'a> {
    ledger: &'a FastPayLedger,
    new: Entries,
}

impl Marks<'_> {
    fn get(&self, key: &str) -> Option<String> {
        self.new
            .iter()
            .rev()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
            .or_else(|| self.ledger.get(key).cloned())
    }
    fn number(&self, key: &str) -> io::Result<Option<u64>> {
        self.get(key)
            .map(|value| value.parse::<u64>().map_err(malformed))
            .transpose()
    }
    fn set(&mut self, key: String, value: String) {
        if self.get(&key).as_deref() != Some(value.as_str()) {
            self.new.push((key, value));
        }
    }
}

fn refuse(detail: impl std::fmt::Display) -> io::Error {
    refusal("validator_signer_double_sign", detail)
}

impl SignerGuard {
    fn check_fastswap_domain(&self, domain: &FastSwapCommitteeDomainV1) -> io::Result<()> {
        if domain.chain.chain_id != self.domain.chain_id
            || hex48(&domain.chain.genesis_hash.0) != self.domain.genesis_hash
        {
            return Err(refusal(
                "validator_signer_domain_refused",
                "request names a chain id or genesis hash this guard does not sign for",
            ));
        }
        Ok(())
    }

    /// The FastSwap counterpart of `reserve`: decides from the record and
    /// appends and syncs before returning, so the caller signs only what is
    /// durably recorded.
    pub(crate) fn reserve_fastswap(
        &self,
        public: &ValidatorPublicKey,
        context: &[u8],
        message: &[u8],
        payload: Option<&str>,
    ) -> io::Result<()> {
        let payload: FastSwapSigningPayloadV1 = serde_json::from_str(payload.ok_or_else(|| {
            refusal(
                "validator_signer_payload_missing",
                "a FastSwap signature needs the typed message as payload_json",
            )
        })?)
        .map_err(|error| malformed(format!("FastSwap payload: {error}")))?;
        let key = key_tag(public)?;
        let mut ledger = self.lanes()?;
        let new = {
            let mut marks = Marks {
                ledger: &ledger,
                new: Vec::new(),
            };
            self.decide_fastswap(&mut marks, &key, public, context, message, payload)?;
            marks.new
        };
        if new.is_empty() {
            return Ok(());
        }
        if new.len() > MAX_ENTRIES_PER_REQUEST {
            return Err(malformed(format!(
                "one request may add at most {MAX_ENTRIES_PER_REQUEST} record entries"
            )));
        }
        self.append_lanes(&mut ledger, new)
    }

    fn decide_fastswap(
        &self,
        marks: &mut Marks<'_>,
        k: &str,
        public: &ValidatorPublicKey,
        context: &[u8],
        message: &[u8],
        payload: FastSwapSigningPayloadV1,
    ) -> io::Result<()> {
        use postfiat_types::{
            FASTLANE_CHECKPOINT_CONTEXT_V1, FASTLANE_CONTROL_CONTEXT_V1,
            FASTLANE_EXIT_VOTE_CONTEXT_V1, FASTSWAP_VOTE_CONTEXT_V1,
        };
        let validator = |id: &str| {
            if id != public.node_id {
                return Err(malformed("the message names another validator"));
            }
            Ok(())
        };
        match payload {
            FastSwapSigningPayloadV1::Vote { vote, effects } => {
                if context != FASTSWAP_VOTE_CONTEXT_V1 {
                    return Err(malformed("a FastSwap vote under another context"));
                }
                same_bytes(vote.signing_bytes(), message)?;
                validator(&vote.validator_id)?;
                self.check_fastswap_domain(&vote.domain)?;
                fastswap_vote(marks, k, &vote, effects.as_ref())
            }
            FastSwapSigningPayloadV1::NewRound { vote } => {
                if context != FASTSWAP_VOTE_CONTEXT_V1 {
                    return Err(malformed("a FastSwap vote under another context"));
                }
                same_bytes(vote.signing_bytes(), message)?;
                validator(&vote.validator_id)?;
                self.check_fastswap_domain(&vote.domain)?;
                fastswap_new_round(marks, k, &vote, message)
            }
            FastSwapSigningPayloadV1::Exit { vote, effects } => {
                if context != FASTLANE_EXIT_VOTE_CONTEXT_V1 {
                    return Err(malformed("a FastLane exit vote under another context"));
                }
                same_bytes(vote.signing_bytes(), message)?;
                validator(&vote.validator_id)?;
                self.check_fastswap_domain(&vote.committee)?;
                if codec(effects.digest())? != vote.effects_digest
                    || effects.exit_id != vote.exit_id
                {
                    return Err(malformed("the exit effects are not the vote's"));
                }
                let epoch = vote.committee.committee_epoch;
                let exit = hex48(&vote.exit_id.0);
                let digest = hex48(&vote.effects_digest.0);
                let exit_key = format!("fse|{k}|{exit}");
                match marks.get(&exit_key) {
                    Some(existing) if existing != digest => {
                        return Err(refuse(format!("exit {exit} was signed with other effects")))
                    }
                    Some(_) => return Ok(()),
                    None => {}
                }
                let holder = format!("exit:{epoch}:{exit}");
                for object in &effects.consumed {
                    reserve_object(marks, k, object, &holder)?;
                }
                marks.set(exit_key, digest);
                Ok(())
            }
            FastSwapSigningPayloadV1::Checkpoint { vote } => {
                if context != FASTLANE_CHECKPOINT_CONTEXT_V1 {
                    return Err(malformed(
                        "a FastLane checkpoint vote under another context",
                    ));
                }
                same_bytes(vote.signing_bytes(), message)?;
                validator(&vote.validator_id)?;
                self.check_fastswap_domain(&vote.checkpoint.committee)?;
                let epoch = vote.checkpoint.committee.committee_epoch;
                let previous = vote
                    .checkpoint
                    .previous_checkpoint_id
                    .map_or_else(|| "none".to_string(), |id| hex48(&id.0));
                let sequence = vote.checkpoint.highest_wal_sequence;
                let digest = hash_hex("postfiat.validator-signer.fastlane-checkpoint.v1", message);
                if marks
                    .number(&format!("fscf|{k}|{epoch}"))?
                    .is_some_and(|floor| sequence < floor)
                {
                    return Err(refusal(
                        "validator_signer_stale_round",
                        "a FastLane checkpoint below the WAL sequence of the node's export",
                    ));
                }
                let slot = format!("fsc|{k}|{epoch}|{previous}");
                if let Some(existing) = marks.get(&slot) {
                    let (seen, seen_digest) = existing
                        .split_once('|')
                        .ok_or_else(|| malformed("checkpoint mark"))?;
                    let seen: u64 = seen.parse().map_err(malformed)?;
                    if sequence < seen {
                        return Err(refusal(
                            "validator_signer_stale_round",
                            "a FastLane checkpoint below a WAL sequence already signed",
                        ));
                    }
                    if sequence == seen && digest != seen_digest {
                        return Err(refuse(
                            "a second, different FastLane checkpoint at one WAL sequence",
                        ));
                    }
                }
                marks.set(slot, format!("{sequence}|{digest}"));
                Ok(())
            }
            FastSwapSigningPayloadV1::Control { vote, action } => {
                if context != FASTLANE_CONTROL_CONTEXT_V1 {
                    return Err(malformed("a FastLane control vote under another context"));
                }
                same_bytes(vote.signing_bytes(), message)?;
                validator(&vote.validator_id)?;
                self.check_fastswap_domain(&vote.committee)?;
                if codec(action.digest())? != vote.action_digest {
                    return Err(malformed("the control action is not the vote's"));
                }
                let (kind, target) = crate::fastswap_control_signing::control_slot(&action)?;
                let epoch = vote.committee.committee_epoch;
                let digest = hex48(&vote.action_digest.0);
                let slot = format!("fsk|{k}|{epoch}|{kind}|{target}");
                match marks.get(&slot) {
                    Some(existing) if existing != digest => Err(refuse(format!(
                        "a different {kind} for target {target} was signed under committee epoch {epoch}"
                    ))),
                    _ => {
                        marks.set(slot, digest);
                        Ok(())
                    }
                }
            }
        }
    }
}

fn fastswap_vote(
    marks: &mut Marks<'_>,
    k: &str,
    vote: &FastSwapVoteV1,
    effects: Option<&FastSwapEffectsV1>,
) -> io::Result<()> {
    let epoch = vote.domain.committee_epoch;
    let swap = hex48(&vote.swap_id.0);
    let digest = hex48(&vote.effects_digest.0);
    let base = format!("{k}|{swap}");
    let prepared = marks.get(&format!("fsw|{base}"));
    let precommit = marks.number(&format!("fsp|{base}"))?;
    let terminal = marks.get(&format!("fst|{base}"));
    let superseded = marks.get(&format!("fsx|{base}")).is_some();
    let digest_matches = |what: &str| match &prepared {
        Some(existing) if *existing != digest => Err(refuse(format!(
            "swap {swap} was prepared with other effects ({what})"
        ))),
        _ => Ok(()),
    };
    let checked_effects = |what: &str| -> io::Result<&FastSwapEffectsV1> {
        let effects =
            effects.ok_or_else(|| malformed(format!("{what} needs its effects in the payload")))?;
        if codec(effects.digest())?.0 != vote.effects_digest.0 || effects.swap_id != vote.swap_id {
            return Err(malformed("the effects are not the vote's"));
        }
        if effects.consumed.is_empty() || !effects.consumed.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err(malformed(
                "consumed objects must be nonempty, sorted, unique",
            ));
        }
        Ok(effects)
    };
    let decision = vote
        .decision
        .ok_or_else(|| malformed("a FastSwap vote without a decision"))?;
    let holder = format!("swap:{epoch}:{swap}");
    match vote.phase {
        FastSwapPhaseV1::Precommit if vote.round == 0 => {
            if decision != FastSwapDecisionV1::Confirm {
                return Err(malformed("a round-zero prepare votes confirm"));
            }
            if precommit.is_some_and(|round| round > 0)
                || marks.get(&format!("fsn|{base}")).is_some()
                || terminal.as_deref() == Some("cancel")
                || superseded
            {
                return Err(refuse(
                    "round-zero prepare is forbidden after recovery or terminal state",
                ));
            }
            if prepared.is_some() {
                digest_matches("prepare")?;
                return Ok(());
            }
            let effects = checked_effects("a round-zero prepare")?;
            for object in &effects.consumed {
                reserve_object(marks, k, object, &holder)?;
            }
            marks.set(format!("fsw|{base}"), digest);
            marks.set(format!("fsp|{base}"), "0".to_string());
            Ok(())
        }
        FastSwapPhaseV1::Precommit => {
            if superseded {
                return Err(refuse(format!(
                    "swap {swap} was superseded; precommit vote is forbidden"
                )));
            }
            if prepared.is_none() {
                return Err(refuse("precommit vote before prepare"));
            }
            digest_matches("precommit")?;
            if precommit.is_some_and(|round| vote.round <= round) {
                return Err(refuse(format!(
                    "swap {swap}: duplicate or stale precommit vote at round {}",
                    vote.round
                )));
            }
            marks.set(format!("fsp|{base}"), vote.round.to_string());
            Ok(())
        }
        FastSwapPhaseV1::Commit => {
            if superseded {
                return Err(refuse(format!(
                    "swap {swap} was superseded; commit vote is forbidden"
                )));
            }
            if prepared.is_none() {
                return Err(refuse("decision lock before prepare"));
            }
            digest_matches("commit")?;
            if precommit.is_some_and(|round| vote.round < round) {
                return Err(refuse(format!("swap {swap}: stale decision lock round")));
            }
            let lock_key = format!("fsl|{base}");
            if let Some(lock) = marks.get(&lock_key) {
                let (round, value) = lock.split_once('|').ok_or_else(|| malformed("lock"))?;
                let round: u64 = round.parse().map_err(malformed)?;
                if vote.round < round || (vote.round == round && value != decision_name(decision)) {
                    return Err(refuse(format!("swap {swap}: conflicting decision lock")));
                }
            }
            if precommit.is_none_or(|round| vote.round > round) {
                marks.set(format!("fsp|{base}"), vote.round.to_string());
            }
            marks.set(
                lock_key,
                format!("{}|{}", vote.round, decision_name(decision)),
            );
            Ok(())
        }
        FastSwapPhaseV1::Effects | FastSwapPhaseV1::CancelApply => {
            let answer = match (vote.phase, decision) {
                (FastSwapPhaseV1::Effects, FastSwapDecisionV1::Confirm) => {
                    if superseded {
                        return Err(refuse(format!(
                            "swap {swap} was superseded; effects vote is forbidden"
                        )));
                    }
                    digest_matches("effects")?;
                    let receipt = vote
                        .receipt_digest
                        .map(|receipt| hex48(&receipt.0))
                        .ok_or_else(|| malformed("an effects vote carries its receipt"))?;
                    format!("confirm|{digest}|{receipt}")
                }
                (FastSwapPhaseV1::CancelApply, FastSwapDecisionV1::Cancel) => "cancel".to_string(),
                _ => {
                    return Err(malformed(
                        "an effects vote confirms; a cancel-apply cancels",
                    ))
                }
            };
            if let Some(existing) = terminal {
                if existing != answer {
                    return Err(refuse(format!(
                        "swap {swap} was signed with another terminal answer"
                    )));
                }
                return Ok(());
            }
            if answer != "cancel" {
                // The node's catch-up: a swap holding one of these objects
                // is superseded and all its reservations are released; the
                // objects are this swap's from now on.
                let effects = checked_effects("an effects vote")?;
                for object in &effects.consumed {
                    supersede_holder(marks, k, object, &holder)?;
                }
                if prepared.is_none() {
                    marks.set(format!("fsw|{base}"), digest);
                }
            }
            marks.set(format!("fst|{base}"), answer);
            Ok(())
        }
        other => Err(malformed(format!(
            "FastSwap vote phase {other:?} is not signed"
        ))),
    }
}

fn object_key(k: &str, object: &postfiat_types::FastObjectKeyV1) -> String {
    format!(
        "fso|{k}|{}|{}",
        bytes_to_hex(&object.object_id.0),
        object.version
    )
}

/// The swap a `swap:<epoch>:<id>` holder names.
fn holder_swap(holder: &str) -> Option<&str> {
    holder
        .strip_prefix("swap:")
        .and_then(|rest| rest.split_once(':'))
        .map(|(_, swap)| swap)
}

/// A swap holder no longer holds its objects once it was signed cancelled
/// or superseded.
fn released(marks: &Marks<'_>, k: &str, holder: &str) -> bool {
    holder_swap(holder).is_some_and(|swap| {
        marks.get(&format!("fst|{k}|{swap}")).as_deref() == Some("cancel")
            || marks.get(&format!("fsx|{k}|{swap}")).is_some()
    })
}

fn reserve_object(
    marks: &mut Marks<'_>,
    k: &str,
    object: &postfiat_types::FastObjectKeyV1,
    holder: &str,
) -> io::Result<()> {
    let key = object_key(k, object);
    if let Some(existing) = marks.get(&key) {
        if existing != holder && !released(marks, k, &existing) {
            return Err(refuse(format!(
                "object {} v{} is already reserved by {existing}",
                bytes_to_hex(&object.object_id.0),
                object.version
            )));
        }
    }
    marks.set(key, holder.to_string());
    Ok(())
}

/// An applied swap's consumed object: another non-terminal swap holding it is
/// superseded; an already-confirmed swap or an exit holding it is a conflict.
fn supersede_holder(
    marks: &mut Marks<'_>,
    k: &str,
    object: &postfiat_types::FastObjectKeyV1,
    holder: &str,
) -> io::Result<()> {
    let key = object_key(k, object);
    if let Some(existing) = marks.get(&key) {
        if existing != holder && !released(marks, k, &existing) {
            let Some(losing) = holder_swap(&existing) else {
                return Err(refuse(format!(
                    "object {} v{} is held by {existing}; an exit and a swap cannot both consume it",
                    bytes_to_hex(&object.object_id.0),
                    object.version
                )));
            };
            let winner = holder_swap(holder).unwrap_or(holder);
            if losing != winner {
                if let Some(terminal) = marks.get(&format!("fst|{k}|{losing}")) {
                    if terminal.as_str() != "cancel" {
                        return Err(refuse(format!(
                            "object {} v{} was already confirmed by swap {losing}; cannot supersede a confirmed swap",
                            bytes_to_hex(&object.object_id.0),
                            object.version
                        )));
                    }
                }
                marks.set(format!("fsx|{k}|{losing}"), winner.to_string());
            }
        }
    }
    marks.set(key, holder.to_string());
    Ok(())
}

fn fastswap_new_round(
    marks: &mut Marks<'_>,
    k: &str,
    vote: &FastSwapNewRoundVoteV1,
    message: &[u8],
) -> io::Result<()> {
    let swap = hex48(&vote.swap_id.0);
    let base = format!("{k}|{swap}");
    match marks.get(&format!("fsw|{base}")) {
        None => return Err(refuse("new-round vote before prepare")),
        Some(existing) if existing != hex48(&vote.effects_digest.0) => {
            return Err(refuse(format!(
                "swap {swap} was prepared with other effects"
            )))
        }
        Some(_) => {}
    }
    if marks.get(&format!("fsx|{base}")).is_some() {
        return Err(refuse(format!("swap {swap} was superseded; no new round")));
    }
    let digest = hash_hex("postfiat.validator-signer.fastswap-new-round.v1", message);
    let precommit = marks.number(&format!("fsp|{base}"))?.unwrap_or(0);
    // `<target>|<vote digest>`; an import writes the target alone.
    let (last, last_digest) = match marks.get(&format!("fsn|{base}")) {
        None => (0, None),
        Some(value) => match value.split_once('|') {
            Some((target, digest)) => (
                target.parse::<u64>().map_err(malformed)?,
                Some(digest.to_string()),
            ),
            None => (value.parse::<u64>().map_err(malformed)?, None),
        },
    };
    if vote.target_round == last && last > 0 {
        // Only the vote already signed for this target, byte for byte.
        return if last_digest.as_deref() == Some(digest.as_str()) {
            Ok(())
        } else {
            Err(refuse(format!(
                "swap {swap}: a different new-round vote for target {last} was signed"
            )))
        };
    }
    if vote.target_round <= last || vote.target_round <= precommit {
        return Err(refuse(format!(
            "swap {swap}: invalid new-round advance to {}",
            vote.target_round
        )));
    }
    if vote.highest_voted_round < precommit {
        return Err(refuse(
            "the new-round vote understates the highest round voted",
        ));
    }
    if let Some(lock) = marks.get(&format!("fsl|{base}")) {
        let (round, value) = lock.split_once('|').ok_or_else(|| malformed("lock"))?;
        let round: u64 = round.parse().map_err(malformed)?;
        let claimed = vote
            .locked_round
            .zip(vote.locked_value)
            .map(|(r, v)| (r, decision_name(v)));
        match claimed {
            Some((r, _)) if r > round => {}
            Some((r, v)) if r == round && v == value => {}
            _ => {
                return Err(refuse(
                    "the new-round vote understates this validator's lock",
                ))
            }
        }
    }
    if let Some(terminal) = marks.get(&format!("fst|{base}")) {
        let decision = if terminal == "cancel" {
            "cancel"
        } else {
            "confirm"
        };
        if vote.terminal_decision.map(decision_name) != Some(decision) {
            return Err(refuse(
                "the new-round vote hides this validator's terminal answer",
            ));
        }
    }
    marks.set(
        format!("fsn|{base}"),
        format!("{}|{digest}", vote.target_round),
    );
    Ok(())
}

/// The vote key of `export.validator_id` among `vote_keys`, or a refusal:
/// an export for a validator whose key this signer does not hold would
/// import nothing.
pub(crate) fn export_keys<'a>(
    vote_keys: &'a [ValidatorPublicKey],
    export: &FastSwapSignerExportV1,
) -> io::Result<Vec<&'a ValidatorPublicKey>> {
    if export.schema != FASTSWAP_SIGNER_EXPORT_SCHEMA_V1 {
        return Err(malformed("not a FastSwap signer export"));
    }
    let keys = vote_keys
        .iter()
        .filter(|key| key.node_id == export.validator_id)
        .collect::<Vec<_>>();
    if keys.is_empty() {
        return Err(refusal(
            "validator_signer_import_empty",
            format!(
                "the FastSwap export is for `{}`, a validator whose key this signer does not hold",
                export.validator_id
            ),
        ));
    }
    Ok(keys)
}

/// Whether an existing `fso` holder swap has already been released (cancelled
/// or superseded) in either the signer's ledger or the incoming export, and is
/// not confirmed in either.
fn imported_holder_released(
    ledger: &FastPayLedger,
    incoming: &std::collections::HashMap<String, String>,
    k: &str,
    holder: &str,
) -> bool {
    let Some(swap) = holder_swap(holder) else {
        return false;
    };
    let fst_key = format!("fst|{k}|{swap}");
    let fsx_key = format!("fsx|{k}|{swap}");
    let confirmed = ledger.get(&fst_key).is_some_and(|v| v.as_str() != "cancel")
        || incoming
            .get(&fst_key)
            .is_some_and(|v| v.as_str() != "cancel");
    if confirmed {
        return false;
    }
    ledger.get(&fst_key).map(String::as_str) == Some("cancel")
        || incoming.get(&fst_key).map(String::as_str) == Some("cancel")
        || ledger.get(&fsx_key).is_some()
        || incoming.get(&fsx_key).is_some()
}

/// Merges one imported value into a recorded one: round marks take the
/// higher value, a lock the higher round (one value per round), superseded
/// marks keep the existing provenance, an object reservation may move to a new
/// holder only if the existing holder swap is already released (cancelled or
/// superseded, never active or confirmed), and everything else must be equal.
fn merge_imported(
    key: &str,
    existing: &str,
    imported: &str,
    ledger: &FastPayLedger,
    incoming: &std::collections::HashMap<String, String>,
) -> io::Result<Option<String>> {
    let kind = key.split('|').next().unwrap_or_default();
    let conflict = || {
        refusal(
            "validator_signer_state_invalid",
            format!("the FastSwap import conflicts with the signer's record at {key}"),
        )
    };
    match kind {
        "fsp" | "fscf" => {
            let (old, new) = (
                existing.parse::<u64>().map_err(malformed)?,
                imported.parse::<u64>().map_err(malformed)?,
            );
            Ok((new > old).then(|| imported.to_string()))
        }
        "fsn" => {
            let target = |value: &str| -> io::Result<u64> {
                value
                    .split('|')
                    .next()
                    .unwrap_or_default()
                    .parse::<u64>()
                    .map_err(malformed)
            };
            Ok((target(imported)? > target(existing)?).then(|| imported.to_string()))
        }
        "fsl" => {
            let parse = |value: &str| -> io::Result<(u64, String)> {
                let (round, decision) = value.split_once('|').ok_or_else(|| malformed("lock"))?;
                Ok((round.parse().map_err(malformed)?, decision.to_string()))
            };
            let (old, new) = (parse(existing)?, parse(imported)?);
            if new.0 == old.0 && new.1 != old.1 {
                return Err(conflict());
            }
            Ok((new.0 > old.0).then(|| imported.to_string()))
        }
        "fsx" => Ok(None),
        "fso" => {
            if existing == imported {
                return Ok(None);
            }
            let k = key.split('|').nth(1).ok_or_else(|| malformed("fso key"))?;
            if imported_holder_released(ledger, incoming, k, existing) {
                Ok(Some(imported.to_string()))
            } else {
                Err(conflict())
            }
        }
        _ if existing == imported => Ok(None),
        _ => Err(conflict()),
    }
}

impl SignerGuard {
    /// Writes a node's exported FastSwap state into the record for the
    /// validator's vote key, so votes made before the move count. Add-only:
    /// round marks are raised, never lowered; a conflicting entry refuses the
    /// whole import before anything is written.
    pub(crate) fn import_fastswap_state(
        &self,
        vote_keys: &[ValidatorPublicKey],
        export: &FastSwapSignerExportV1,
    ) -> io::Result<ImportCount> {
        let keys = export_keys(vote_keys, export)?;
        let mut ledger = self.lanes()?;
        let mut entries = Vec::new();
        for public in keys {
            let k = key_tag(public)?;
            for swap in &export.swaps {
                let base = format!("{k}|{}", swap.swap_id);
                let confirm_terminal = swap
                    .terminal
                    .as_deref()
                    .is_some_and(|value| value != "cancel");
                if swap.superseded && confirm_terminal {
                    return Err(refusal(
                        "validator_signer_state_invalid",
                        format!(
                            "the FastSwap import marks swap {} as both confirmed and superseded",
                            swap.swap_id
                        ),
                    ));
                }
                if swap.superseded
                    && ledger
                        .get(&format!("fst|{base}"))
                        .is_some_and(|value| value.as_str() != "cancel")
                {
                    return Err(refusal(
                        "validator_signer_state_invalid",
                        format!(
                            "the FastSwap import supersedes swap {}, which the signer already confirmed",
                            swap.swap_id
                        ),
                    ));
                }
                if confirm_terminal && ledger.get(&format!("fsx|{base}")).is_some() {
                    return Err(refusal(
                        "validator_signer_state_invalid",
                        format!(
                            "the FastSwap import confirms swap {}, which the signer already marked superseded",
                            swap.swap_id
                        ),
                    ));
                }
                entries.push((format!("fsw|{base}"), swap.effects_digest.clone()));
                entries.push((
                    format!("fsp|{base}"),
                    swap.highest_precommit_round.to_string(),
                ));
                if swap.highest_new_round_vote > 0 {
                    entries.push((
                        format!("fsn|{base}"),
                        swap.highest_new_round_vote.to_string(),
                    ));
                }
                if let Some((round, value)) = &swap.lock {
                    entries.push((format!("fsl|{base}"), format!("{round}|{value}")));
                }
                if let Some(terminal) = &swap.terminal {
                    entries.push((format!("fst|{base}"), terminal.clone()));
                }
                if swap.superseded {
                    entries.push((format!("fsx|{base}"), "superseded".to_string()));
                }
            }
            for (exit, digest) in &export.exits {
                entries.push((format!("fse|{k}|{exit}"), digest.clone()));
            }
            for (object, version, holder) in &export.reservations {
                entries.push((format!("fso|{k}|{object}|{version}"), holder.clone()));
            }
            if let Some(sequence) = export.checkpoint_floor {
                entries.push((
                    format!("fscf|{k}|{}", export.committee_epoch),
                    sequence.to_string(),
                ));
            }
            for (control_epoch, kind, target, digest) in &export.controls {
                entries.push((
                    format!("fsk|{k}|{control_epoch}|{kind}|{target}"),
                    digest.clone(),
                ));
            }
        }
        let mut incoming_releases = std::collections::HashMap::new();
        for (key, value) in &entries {
            if key.starts_with("fst|") || key.starts_with("fsx|") {
                if let Some(previous) = incoming_releases.insert(key.clone(), value.clone()) {
                    if previous != *value {
                        return Err(refusal(
                            "validator_signer_state_invalid",
                            format!("the FastSwap import has conflicting entries for {key}"),
                        ));
                    }
                }
            }
        }
        for (key, value) in &incoming_releases {
            if let Some(rest) = key.strip_prefix("fst|") {
                if value.as_str() != "cancel"
                    && incoming_releases.contains_key(&format!("fsx|{rest}"))
                {
                    return Err(refusal(
                        "validator_signer_state_invalid",
                        format!(
                            "the FastSwap import marks {rest} as both confirmed and superseded"
                        ),
                    ));
                }
            }
        }
        let read = entries.len();
        let mut fresh = Vec::new();
        let mut staged = std::collections::HashMap::new();
        for (key, value) in entries {
            let merged = match staged.get(&key).or_else(|| ledger.get(&key)) {
                None => Some(value),
                Some(existing) => {
                    merge_imported(&key, existing, &value, &ledger, &incoming_releases)?
                }
            };
            if let Some(next) = merged {
                staged.insert(key.clone(), next.clone());
                fresh.push((key, next));
            }
        }
        let added = fresh.len();
        for chunk in fresh.chunks(1_024) {
            self.append_lanes(&mut ledger, chunk.to_vec())?;
        }
        Ok(ImportCount { read, added })
    }
}
