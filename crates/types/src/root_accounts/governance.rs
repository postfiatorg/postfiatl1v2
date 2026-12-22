//! Independent governance authorization for the root-account genesis profile.
use super::{ChainHash, ROOT};
use crate::GovernanceActionBatch;
use postfiat_crypto_provider::{hex_to_bytes, signature};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const GOVERNANCE_CONTEXT: &[u8] = b"postfiat-l1-v2/governance/v2";
const MAX_MEMBERS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceMember {
    pub id: String,
    pub public_key_hex: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceRoster {
    pub members: Vec<GovernanceMember>,
    pub threshold: u16,
}

impl GovernanceRoster {
    pub fn validate(&self) -> Result<(), String> {
        if self.threshold == 0
            || usize::from(self.threshold) > self.members.len()
            || self.members.len() > MAX_MEMBERS
        {
            return Err("invalid governance threshold or roster size".into());
        }
        let mut keys = BTreeSet::new();
        let mut ids = BTreeSet::new();
        for member in &self.members {
            if member.id.is_empty()
                || member.id.len() > 64
                || !member.id.bytes().all(|b| b.is_ascii_graphic())
                || !ids.insert(&member.id)
                || !keys.insert(&member.public_key_hex)
            {
                return Err("governance members must have distinct identities and keys".into());
            }
            let key = canonical_hex(&member.public_key_hex, ROOT.public_key_len())?;
            signature::validate_public_key(ROOT, &key).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

/// Check before hashing or decoding any individual governance witnesses.
pub fn governance_work_fits(signatures: usize, limit: Option<std::num::NonZeroU32>) -> bool {
    let units = limit.map_or(super::DEFAULT_VERIFICATION_UNITS, |limit| limit.get());
    signatures <= (u64::from(units) / super::ROOT_VERIFY_FEE) as usize
}

fn canonical_hex(input: &str, len: usize) -> Result<Vec<u8>, String> {
    if input.len() != 2 * len
        || !input
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("invalid governance credential encoding".into());
    }
    hex_to_bytes(input).map_err(|e| e.to_string())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceWitness {
    pub position: u16,
    pub signature_hex: String,
}

/// A fee payer authorizes this exact governance body using its own spend sequence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceRelayFee {
    pub payer: String,
    pub epoch: u64,
    pub sequence: u64,
    pub fee: u64,
    pub scheme: String,
    pub public_key_hex: String,
    pub signature_hex: String,
}

impl GovernanceRelayFee {
    pub fn verification_work(&self) -> u64 {
        if self.scheme == ROOT.algorithm_id() {
            super::ROOT_VERIFY_FEE
        } else {
            super::everyday_work(&self.scheme)
        }
    }

    pub fn signed_message(body: &[u8; 48]) -> Vec<u8> {
        [
            b"postfiat.account.governance-relay-fee.v1\0".as_slice(),
            body,
        ]
        .concat()
    }

    pub fn verify(&self, body: &[u8; 48]) -> Result<(), String> {
        let recovery = self.scheme == ROOT.algorithm_id();
        let scheme = if recovery {
            ROOT
        } else {
            super::everyday_scheme(&self.scheme).ok_or("unknown governance fee scheme")?
        };
        if (!recovery && self.epoch == 0)
            || self.sequence == 0
            || self.fee < self.verification_work()
            || !super::RootAddress::is_canonical(&self.payer)
        {
            return Err("invalid governance relay fee terms".into());
        }
        let key = canonical_hex(&self.public_key_hex, scheme.public_key_len())?;
        let sig = canonical_hex(&self.signature_hex, scheme.signature_len())?;
        signature::verify(
            scheme,
            &key,
            &super::everyday_context(self.epoch),
            &Self::signed_message(body),
            &sig,
        )
        .map_err(|_| "invalid governance relay fee signature".into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceApproval {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lane_control: Option<LaneControlChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_fee: Option<GovernanceRelayFee>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub successor: Option<EverydaySuccessor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_parameter_nonce: Option<u64>,
    pub nonce: u64,
    pub inclusion_height: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_roster: Option<GovernanceRoster>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roster_effective_height: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_roster_nonce: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retire_everyday_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub witnesses: Vec<GovernanceWitness>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledGovernanceRoster {
    pub nonce: u64,
    pub height: u64,
    pub roster: GovernanceRoster,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EverydaySuccessor {
    pub scheme: String,
    pub effective_height: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledAccountParameters {
    pub nonce: u64,
    pub successor: EverydaySuccessor,
}

/// A hash-governed, single-use committee action at its exact execution height.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScheduledLaneControl {
    pub governance_nonce: u64,
    pub effective_height: u64,
    pub committee: crate::FastSwapCommitteeDomainV1,
    pub action_digest: crate::FastSwapOpaqueHashV1,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LaneControlChange {
    StopPrepare {
        committee: crate::FastSwapCommitteeDomainV1,
        policy_epoch: u64,
    },
    Schedule {
        committee: crate::FastSwapCommitteeDomainV1,
        action_digest: crate::FastSwapOpaqueHashV1,
        effective_height: u64,
    },
    Cancel {
        scheduled_nonce: u64,
    },
}

impl LaneControlChange {
    pub fn apply(
        &self,
        ledger: &mut crate::LedgerState,
        nonce: u64,
        height: u64,
    ) -> Result<(), String> {
        if !cfg!(feature = "new-devnet-accounts") || ledger.everyday_key_owners.is_none() {
            return Err("lane control schedule requires the account profile".into());
        }
        let pending = ledger.scheduled_lane_control.as_ref();
        match self {
            Self::StopPrepare { .. } => {
                return Err("a prepare stop requires a validator decision".into())
            }
            Self::Schedule {
                committee,
                action_digest,
                effective_height,
            } => {
                if *effective_height <= height
                    || pending.is_some_and(|row| row.effective_height >= height)
                    || ledger
                        .fastswap_committees
                        .last()
                        .is_none_or(|current| &current.domain != committee)
                {
                    return Err("lane control requires the current committee, a free schedule and a future height".into());
                }
                ledger.scheduled_lane_control = Some(ScheduledLaneControl {
                    governance_nonce: nonce,
                    effective_height: *effective_height,
                    committee: committee.clone(),
                    action_digest: *action_digest,
                });
            }
            Self::Cancel { scheduled_nonce } => {
                if pending.is_none_or(|row| {
                    row.governance_nonce != *scheduled_nonce || height >= row.effective_height
                }) {
                    return Err("lane cancellation must name a pending governance nonce before its effective height".into());
                }
                ledger.scheduled_lane_control = None;
            }
        }
        Ok(())
    }
}

/// The typed batch includes every scheduled effective height and all inner registration proofs.
pub fn governance_body(
    hash: ChainHash,
    genesis_digest: &[u8; 48],
    batch: &GovernanceActionBatch,
) -> Result<[u8; 48], String> {
    let auth = batch
        .root_approval
        .as_ref()
        .ok_or("missing governance authorization")?;
    let mut unsigned = batch.clone();
    unsigned.root_approval = None;
    // Account consent precedes the validator signatures over the complete envelope.
    unsigned.validator_decision_v1 = None;
    let mut bytes = serde_json::to_vec(&(
        auth.nonce,
        auth.inclusion_height,
        &auth.next_roster,
        (super::EVERYDAY.algorithm_id(), auth.retire_everyday_at),
        unsigned,
    ))
    .map_err(|e| e.to_string())?;
    auth.append_schedule(&mut bytes);
    Ok(hash.digest(&[
        b"postfiat.account-governance.batch.v1\0",
        genesis_digest,
        &bytes,
    ]))
}

/// A roster or retirement change may be submitted without a legacy business action.
pub fn account_policy_batch_id(
    hash: ChainHash,
    genesis_digest: &[u8; 48],
    approval: &GovernanceApproval,
) -> Result<String, String> {
    if approval.next_roster.is_none()
        && approval.retire_everyday_at.is_none()
        && approval.successor.is_none()
        && approval.lane_control.is_none()
    {
        return Err("empty account policy change".into());
    }
    let mut fields = serde_json::to_vec(&(
        approval.nonce,
        approval.inclusion_height,
        &approval.next_roster,
        (super::EVERYDAY.algorithm_id(), approval.retire_everyday_at),
    ))
    .map_err(|e| e.to_string())?;
    approval.append_schedule(&mut fields);
    Ok(postfiat_crypto_provider::bytes_to_hex(&hash.digest(&[
        b"postfiat.account-governance.policy-id.v1\0",
        genesis_digest,
        &fields,
    ])))
}

pub fn governance_member_message(body: &[u8; 48], id: &str) -> Vec<u8> {
    let mut message = body.to_vec();
    message.extend((id.len() as u32).to_be_bytes());
    message.extend(id.as_bytes());
    message.push(3);
    message
}

impl GovernanceApproval {
    fn append_schedule(&self, bytes: &mut Vec<u8>) {
        if let Some(change) = &self.lane_control {
            bytes.extend_from_slice(b"\0postfiat.governance.lane-control.v1\0");
            bytes.extend(serde_json::to_vec(change).expect("typed lane control schedule"));
        }
        if let Some(fee) = &self.relay_fee {
            bytes.extend_from_slice(b"\0postfiat.governance.fee-terms.v1\0");
            bytes.extend(
                serde_json::to_vec(&(
                    &fee.payer,
                    fee.epoch,
                    fee.sequence,
                    fee.fee,
                    &fee.scheme,
                    &fee.public_key_hex,
                ))
                .expect("fee fields"),
            );
        }
        if self.successor.is_some() || self.cancel_parameter_nonce.is_some() {
            bytes.extend_from_slice(b"\0postfiat.account.parameters.v1\0");
            bytes.extend(
                serde_json::to_vec(&(&self.successor, self.cancel_parameter_nonce))
                    .expect("scalar parameters"),
            );
        }
        if self.roster_effective_height.is_some() || self.cancel_roster_nonce.is_some() {
            bytes.extend_from_slice(b"\0postfiat.governance.schedule.v1\0");
            for value in [self.roster_effective_height, self.cancel_roster_nonce] {
                bytes.push(u8::from(value.is_some()));
                if let Some(number) = value {
                    bytes.extend_from_slice(&number.to_be_bytes());
                }
            }
        }
    }

    pub fn roster_height(&self) -> Option<u64> {
        self.roster_effective_height
            .or_else(|| self.inclusion_height.checked_add(1))
    }

    pub fn validate_parameters(
        &self,
        current: Option<&ScheduledAccountParameters>,
        lane: Option<&ScheduledLaneControl>,
        cutoff: Option<u64>,
        height: u64,
    ) -> Result<(), String> {
        let pending_lane = lane.filter(|row| height < row.effective_height);
        if self.successor.is_some() && (pending_lane.is_some() || self.lane_control.is_some()) {
            return Err("an ordinary parameter bundle is already pending".into());
        }
        if let Some(change) = &self.lane_control {
            if self.cancel_parameter_nonce.is_some() || self.retire_everyday_at.is_some() {
                return Err(
                    "lane changes and emergency retirement must be separate actions".into(),
                );
            }
            match change {
                LaneControlChange::StopPrepare { .. } => {}
                LaneControlChange::Schedule {
                    effective_height, ..
                } => {
                    if *effective_height <= height
                        || lane.is_some_and(|row| row.effective_height >= height)
                        || current.is_some_and(|row| row.successor.effective_height > height)
                    {
                        return Err(
                            "lane control requires an unoccupied ordinary parameter slot".into(),
                        );
                    }
                }
                LaneControlChange::Cancel { scheduled_nonce } => {
                    if pending_lane.is_none_or(|row| row.governance_nonce != *scheduled_nonce) {
                        return Err(
                            "lane cancellation must name the pending parameter nonce".into()
                        );
                    }
                }
            }
        }
        if let Some(cancel) = self.cancel_parameter_nonce {
            if self.retire_everyday_at.is_none()
                || self.successor.is_some()
                || !(current.is_some_and(|row| {
                    row.nonce == cancel && height < row.successor.effective_height
                }) || pending_lane.is_some_and(|row| row.governance_nonce == cancel))
            {
                return Err("retirement cancellation must name the pending parameter nonce".into());
            }
        }
        if let Some(next) = &self.successor {
            if current.is_some()
                || next.scheme != super::SUCCESSOR.algorithm_id()
                || next.effective_height <= height
                || cutoff.is_none_or(|h| next.effective_height < h)
            {
                return Err(
                    "invalid successor suite, activation height or occupied parameter slot".into(),
                );
            }
        }
        Ok(())
    }

    pub fn validate_schedule(
        &self,
        pending: Option<&ScheduledGovernanceRoster>,
        height: u64,
    ) -> Result<(), String> {
        let pending = pending.filter(|row| row.height > height);
        if self.roster_effective_height.is_some() && self.next_roster.is_none() {
            return Err("roster effective height requires a replacement roster".into());
        }
        if let Some(nonce) = self.cancel_roster_nonce {
            if self.retire_everyday_at.is_none()
                || self.next_roster.is_some()
                || pending.is_none_or(|row| row.nonce != nonce)
            {
                return Err("retirement cancellation must name the pending roster nonce".into());
            }
        }
        if self.next_roster.is_some()
            && (pending.is_some() || self.roster_height().is_none_or(|h| h <= height))
        {
            return Err("roster change requires a free slot and a future height".into());
        }
        Ok(())
    }

    pub fn verify(
        &self,
        roster: &GovernanceRoster,
        previous: u64,
        height: u64,
        body: &[u8; 48],
    ) -> Result<(), String> {
        if height == 0
            || self.inclusion_height != height
            || previous.checked_add(1) != Some(self.nonce)
        {
            return Err("incorrect governance nonce or inclusion height".into());
        }
        roster.validate()?;
        if self.witnesses.len() < usize::from(roster.threshold)
            || self.witnesses.len() > roster.members.len()
        {
            return Err("governance threshold not met".into());
        }
        if let Some(next) = &self.next_roster {
            next.validate()?;
        }
        let mut previous = None;
        for witness in &self.witnesses {
            if previous.is_some_and(|position| position >= witness.position) {
                return Err("governance witness positions must increase".into());
            }
            previous = Some(witness.position);
            let member = roster
                .members
                .get(usize::from(witness.position))
                .ok_or("unknown governance member")?;
            let key = canonical_hex(&member.public_key_hex, ROOT.public_key_len())?;
            let sig = canonical_hex(&witness.signature_hex, ROOT.signature_len())?;
            signature::verify(
                ROOT,
                &key,
                GOVERNANCE_CONTEXT,
                &governance_member_message(body, &member.id),
                &sig,
            )
            .map_err(|_| "invalid governance signature")?;
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
mod tests {
    use super::*;
    use postfiat_crypto_provider::bytes_to_hex;

    #[test]
    fn ordered_governance_members_sign_the_same_batch_at_the_next_nonce() {
        let capacity = std::num::NonZeroU32::new(256);
        assert!(governance_work_fits(2, capacity));
        assert!(!governance_work_fits(3, capacity));
        let keys = [1, 2, 3].map(|seed| signature::root_key_from_seeds(&[seed; 96]));
        let roster = GovernanceRoster {
            members: keys
                .iter()
                .enumerate()
                .map(|(i, key)| GovernanceMember {
                    id: format!("member-{i}"),
                    public_key_hex: bytes_to_hex(&key.public_key),
                })
                .collect(),
            threshold: 2,
        };
        let mut batch = GovernanceActionBatch::new("account-policy", vec![]);
        batch.root_approval = Some(GovernanceApproval {
            lane_control: None,
            relay_fee: None,
            successor: None,
            cancel_parameter_nonce: None,
            nonce: 1,
            inclusion_height: 8,
            next_roster: None,
            roster_effective_height: None,
            cancel_roster_nonce: None,
            retire_everyday_at: Some(10),
            witnesses: vec![],
        });
        let body = governance_body(ChainHash::Sha3_384, &[9; 48], &batch).unwrap();
        let approval = batch.root_approval.as_mut().unwrap();
        for pos in [0usize, 2] {
            let message = governance_member_message(&body, &roster.members[pos].id);
            let signature =
                signature::sign(ROOT, &keys[pos].private_key, GOVERNANCE_CONTEXT, &message)
                    .unwrap();
            approval.witnesses.push(GovernanceWitness {
                position: pos as u16,
                signature_hex: bytes_to_hex(&signature),
            });
        }
        assert!(approval.verify(&roster, 0, 8, &body).is_ok());
        assert!(approval.verify(&roster, 1, 8, &body).is_err());
        assert!(approval.verify(&roster, 0, 9, &body).is_err());
        let mut duplicate = approval.clone();
        duplicate.witnesses[1] = duplicate.witnesses[0].clone();
        assert!(duplicate.verify(&roster, 0, 8, &body).is_err());
        duplicate.witnesses.pop();
        assert!(duplicate.verify(&roster, 0, 8, &body).is_err());
        let mut revised = roster.clone();
        revised.members[1].public_key_hex = revised.members[0].public_key_hex.clone();
        assert!(revised.validate().is_err());
        batch.root_approval.as_mut().unwrap().retire_everyday_at = Some(11);
        let changed = governance_body(ChainHash::Sha3_384, &[9; 48], &batch).unwrap();
        assert!(batch
            .root_approval
            .unwrap()
            .verify(&roster, 0, 8, &changed)
            .is_err());
    }
}
