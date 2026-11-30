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
//!   version is reserved by one swap (`input already reserved`), and may be
//!   reserved again only after that swap was signed cancelled (`ApplyCancel`
//!   releases reservations); no round-zero prepare after a precommit vote
//!   above round 0, a new-round vote or a cancel (`round-zero prepare is
//!   forbidden after recovery or terminal state`).
//! - **Precommit vote, round r > 0**: after a prepare of the same swap and
//!   effects, and r above every precommit round signed for the swap
//!   (`duplicate or stale precommit vote`).
//! - **Commit vote (decision lock)**: after a prepare of the same effects; r
//!   not below the highest precommit round (`stale decision lock round`);
//!   not below the lock, and at the lock's round only with its decision
//!   (`conflicting decision lock`).
//! - **New-round vote**: target is the last target plus one and above every
//!   precommit round (`invalid new-round advance`). Its claims about this
//!   validator may not understate what the key signed: highest voted round,
//!   lock round and value, and terminal decision.
//! - **Effects and cancel-apply votes**: one terminal answer per swap
//!   (confirm with one effects and receipt digest, or cancel); confirm after
//!   cancel or cancel after confirm is refused (`confirm after cancel
//!   tombstone`).
//! - **Exit vote**: one effects digest per exit; its consumed object versions
//!   may hold no other swap's or exit's reservation (`exit and swap
//!   reservation are mutually exclusive`).
//! - **Checkpoint vote** (the node has no rule; it signs its current state):
//!   per previous checkpoint, the WAL sequence never goes back, and one
//!   checkpoint per sequence.
//! - **Control vote** (`fastswap-control-vote-sign`): one action per
//!   (committee epoch, kind, target), as the command's own record.
//!
//! The signer cannot read rounds or inputs from the bytes alone, so the
//! request carries the typed message (`FastSwapSigningPayloadV1`); the signer
//! encodes it again and refuses unless the bytes match.

use super::fastpay::{key_tag, Entries, FastPayLedger};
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
        if domain.chain.chain_id != self.state.domain.chain_id
            || hex48(&domain.chain.genesis_hash.0) != self.state.domain.genesis_hash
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
        &mut self,
        public: &ValidatorPublicKey,
        context: &[u8],
        message: &[u8],
        payload: Option<&str>,
    ) -> io::Result<()> {
        if self.poisoned {
            return Err(refusal(
                "validator_signer_state_unavailable",
                "a persistence failure requires operator inspection and restart",
            ));
        }
        let payload: FastSwapSigningPayloadV1 = serde_json::from_str(payload.ok_or_else(|| {
            refusal(
                "validator_signer_payload_missing",
                "a FastSwap signature needs the typed message as payload_json",
            )
        })?)
        .map_err(|error| malformed(format!("FastSwap payload: {error}")))?;
        let key = key_tag(public)?;
        let new = {
            let ledger = self.fastpay.as_ref().ok_or_else(|| {
                refusal(
                    "validator_signer_state_unavailable",
                    "the lane record is not open",
                )
            })?;
            let mut marks = Marks {
                ledger,
                new: Vec::new(),
            };
            self.decide_fastswap(&mut marks, &key, public, context, message, payload)?;
            marks.new
        };
        if new.is_empty() {
            return Ok(());
        }
        let (line, entries) = FastPayLedger::encode(new)?;
        let ledger = self.fastpay.as_mut().expect("checked above");
        if let Err(error) = ledger.append(&line, entries) {
            self.poisoned = true;
            return Err(refusal("validator_signer_state_unavailable", error));
        }
        Ok(())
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
                self.fastswap_vote(marks, k, &vote, effects.as_ref())
            }
            FastSwapSigningPayloadV1::NewRound { vote } => {
                if context != FASTSWAP_VOTE_CONTEXT_V1 {
                    return Err(malformed("a FastSwap vote under another context"));
                }
                same_bytes(vote.signing_bytes(), message)?;
                validator(&vote.validator_id)?;
                self.check_fastswap_domain(&vote.domain)?;
                fastswap_new_round(marks, k, &vote)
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
                let exit_key = format!("fse|{k}|{epoch}|{exit}");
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

    fn fastswap_vote(
        &self,
        marks: &mut Marks<'_>,
        k: &str,
        vote: &FastSwapVoteV1,
        effects: Option<&FastSwapEffectsV1>,
    ) -> io::Result<()> {
        let epoch = vote.domain.committee_epoch;
        let swap = hex48(&vote.swap_id.0);
        let digest = hex48(&vote.effects_digest.0);
        let base = format!("{k}|{epoch}|{swap}");
        let prepared = marks.get(&format!("fsw|{base}"));
        let precommit = marks.number(&format!("fsp|{base}"))?;
        let terminal = marks.get(&format!("fst|{base}"));
        let digest_matches = |what: &str| match &prepared {
            Some(existing) if *existing != digest => Err(refuse(format!(
                "swap {swap} was prepared with other effects ({what})"
            ))),
            _ => Ok(()),
        };
        let decision = vote
            .decision
            .ok_or_else(|| malformed("a FastSwap vote without a decision"))?;
        match vote.phase {
            FastSwapPhaseV1::Precommit if vote.round == 0 => {
                if decision != FastSwapDecisionV1::Confirm {
                    return Err(malformed("a round-zero prepare votes confirm"));
                }
                if precommit.is_some_and(|round| round > 0)
                    || marks.get(&format!("fsn|{base}")).is_some()
                    || terminal.as_deref() == Some("cancel")
                {
                    return Err(refuse(
                        "round-zero prepare is forbidden after recovery or terminal state",
                    ));
                }
                if prepared.is_some() {
                    digest_matches("prepare")?;
                    return Ok(());
                }
                let effects = effects.ok_or_else(|| {
                    malformed("a round-zero prepare needs its effects in the payload")
                })?;
                if codec(effects.digest())?.0 != vote.effects_digest.0
                    || effects.swap_id != vote.swap_id
                {
                    return Err(malformed("the effects are not the vote's"));
                }
                if effects.consumed.is_empty()
                    || !effects.consumed.windows(2).all(|pair| pair[0] < pair[1])
                {
                    return Err(malformed("prepare inputs must be nonempty, sorted, unique"));
                }
                let holder = format!("swap:{epoch}:{swap}");
                for object in &effects.consumed {
                    reserve_object(marks, k, object, &holder)?;
                }
                marks.set(format!("fsw|{base}"), digest);
                marks.set(format!("fsp|{base}"), "0".to_string());
                Ok(())
            }
            FastSwapPhaseV1::Precommit => {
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
                    if vote.round < round
                        || (vote.round == round && value != decision_name(decision))
                    {
                        return Err(refuse(format!("swap {swap}: conflicting decision lock")));
                    }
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
                        digest_matches("effects")?;
                        let receipt = vote
                            .receipt_digest
                            .map(|receipt| hex48(&receipt.0))
                            .ok_or_else(|| malformed("an effects vote carries its receipt"))?;
                        format!("confirm|{digest}|{receipt}")
                    }
                    (FastSwapPhaseV1::CancelApply, FastSwapDecisionV1::Cancel) => {
                        "cancel".to_string()
                    }
                    _ => {
                        return Err(malformed(
                            "an effects vote confirms; a cancel-apply cancels",
                        ))
                    }
                };
                match terminal {
                    Some(existing) if existing != answer => Err(refuse(format!(
                        "swap {swap} was signed with another terminal answer"
                    ))),
                    _ => {
                        marks.set(format!("fst|{base}"), answer);
                        Ok(())
                    }
                }
            }
            other => Err(malformed(format!(
                "FastSwap vote phase {other:?} is not signed"
            ))),
        }
    }
}

fn reserve_object(
    marks: &mut Marks<'_>,
    k: &str,
    object: &postfiat_types::FastObjectKeyV1,
    holder: &str,
) -> io::Result<()> {
    let object_key = format!(
        "fso|{k}|{}|{}",
        bytes_to_hex(&object.object_id.0),
        object.version
    );
    if let Some(existing) = marks.get(&object_key) {
        if existing != holder {
            // A swap signed cancelled released its reservation.
            let released = existing
                .strip_prefix("swap:")
                .and_then(|rest| rest.split_once(':'))
                .is_some_and(|(epoch, swap)| {
                    marks.get(&format!("fst|{k}|{epoch}|{swap}")).as_deref() == Some("cancel")
                });
            if !released {
                return Err(refuse(format!(
                    "object {} v{} is already reserved by {existing}",
                    bytes_to_hex(&object.object_id.0),
                    object.version
                )));
            }
        }
    }
    marks.set(object_key, holder.to_string());
    Ok(())
}

fn fastswap_new_round(
    marks: &mut Marks<'_>,
    k: &str,
    vote: &FastSwapNewRoundVoteV1,
) -> io::Result<()> {
    let epoch = vote.domain.committee_epoch;
    let swap = hex48(&vote.swap_id.0);
    let base = format!("{k}|{epoch}|{swap}");
    match marks.get(&format!("fsw|{base}")) {
        None => return Err(refuse("new-round vote before prepare")),
        Some(existing) if existing != hex48(&vote.effects_digest.0) => {
            return Err(refuse(format!(
                "swap {swap} was prepared with other effects"
            )))
        }
        Some(_) => {}
    }
    let precommit = marks.number(&format!("fsp|{base}"))?.unwrap_or(0);
    let last = marks.number(&format!("fsn|{base}"))?.unwrap_or(0);
    if vote.target_round == last && last > 0 {
        // The node re-sends the vote it already made for this target.
        return Ok(());
    }
    if vote.target_round != last.saturating_add(1) || vote.target_round <= precommit {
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
    marks.set(format!("fsn|{base}"), vote.target_round.to_string());
    Ok(())
}

impl SignerGuard {
    /// At initialization: writes a node's exported FastSwap state into the
    /// record for each vote key, so votes made before the move count.
    pub(crate) fn import_fastswap_state(
        &mut self,
        vote_keys: &[ValidatorPublicKey],
        export: &FastSwapSignerExportV1,
    ) -> io::Result<usize> {
        if export.schema != FASTSWAP_SIGNER_EXPORT_SCHEMA_V1 {
            return Err(malformed("not a FastSwap signer export"));
        }
        let ledger = self.fastpay.as_mut().ok_or_else(|| {
            refusal(
                "validator_signer_state_unavailable",
                "the lane record is not open",
            )
        })?;
        let mut entries = Vec::new();
        for public in vote_keys
            .iter()
            .filter(|key| key.node_id == export.validator_id)
        {
            let k = key_tag(public)?;
            let epoch = export.committee_epoch;
            for swap in &export.swaps {
                let base = format!("{k}|{epoch}|{}", swap.swap_id);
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
            }
            for (object, version, holder) in &export.reservations {
                entries.push((format!("fso|{k}|{object}|{version}"), holder.clone()));
            }
            for (control_epoch, kind, target, digest) in &export.controls {
                entries.push((
                    format!("fsk|{k}|{control_epoch}|{kind}|{target}"),
                    digest.clone(),
                ));
            }
        }
        let imported = entries.len();
        for chunk in entries.chunks(2_000) {
            let (line, entries) = FastPayLedger::encode(chunk.to_vec())?;
            ledger.append(&line, entries)?;
        }
        Ok(imported)
    }
}
