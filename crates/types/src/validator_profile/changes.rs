use super::*;

pub const GOVERNANCE_CONTEXT: &[u8] = b"postfiat-l1-v2/validator-governance/v2";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Change {
    Admit {
        binding: Box<ValidatorBinding>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        vote_proof: Option<String>,
        emergency_proof: String,
        link_proof: String,
    },
    Remove {
        validator_id: String,
    },
    Rotate {
        validator_id: String,
        new_vote_key: String,
    },
    Retire {
        readiness_digest: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cancel_rotation_nonce: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub position: u16,
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidatorChange {
    pub nonce: u64,
    pub first_effective: u64,
    pub previous_roster: String,
    pub change: Change,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replacement_proof: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_approval: Option<String>,
    pub governance: Vec<Approval>,
}

pub struct ValidatorEpoch {
    pub number: u64,
    pub scheme: SignatureScheme,
    pub members: Vec<ValidatorBinding>,
}

impl ValidatorEpoch {
    pub fn digest(&self, hash: ChainHash) -> Result<[u8; 48], String> {
        roster_digest(hash, self.scheme, &self.members)
    }

    /// `cap`: the active validator cap of the change's rules. A committed
    /// journal row was already checked under its own height's rules when it
    /// was accepted, so replaying the journal passes the largest cap.
    fn apply(&mut self, change: &ValidatorChange, cap: usize) -> Result<(), String> {
        match &change.change {
            Change::Admit { binding, .. } => {
                if self.members.len() >= cap {
                    return Err(format!(
                        "admission exceeds the active validator cap of {cap}"
                    ));
                }
                let index = self
                    .members
                    .binary_search_by(|m| m.validator_id.cmp(&binding.validator_id))
                    .err()
                    .ok_or("validator already admitted")?;
                self.members.insert(index, (**binding).clone());
            }
            Change::Remove { validator_id } => {
                let index = self
                    .members
                    .binary_search_by(|m| m.validator_id.cmp(validator_id))
                    .map_err(|_| "validator is not on the roster")?;
                self.members.remove(index);
            }
            Change::Rotate {
                validator_id,
                new_vote_key,
            } => {
                let member = self
                    .members
                    .iter_mut()
                    .find(|v| v.validator_id == *validator_id)
                    .ok_or("unregistered validator")?;
                member.vote_key.clone_from(new_vote_key);
            }
            Change::Retire { .. } => self.scheme = EMERGENCY,
        }
        self.number = self
            .number
            .checked_add(1)
            .ok_or("validator epoch overflow")?;
        Ok(())
    }
}

impl ValidatorGenesis {
    /// Roster that must authorize a proposed change, including earlier pending activations.
    pub fn epoch_before_change(
        &self,
        journal: &[ValidatorChange],
        included: u64,
        first_effective: u64,
        change: &Change,
    ) -> Result<ValidatorEpoch, String> {
        let pending = effective_schedule(journal);
        let pending = pending
            .into_iter()
            .filter(|c| c.first_effective > included)
            .collect::<Vec<_>>();
        let mut epoch = self.epoch_at(journal, included)?;
        match change {
            Change::Admit { .. } | Change::Remove { .. } | Change::Rotate { .. }
                if !pending.is_empty() =>
            {
                return Err("validator change conflicts with pending schedule".into())
            }
            Change::Retire {
                cancel_rotation_nonce,
                ..
            } => {
                let rotation = pending
                    .iter()
                    .copied()
                    .find(|c| !matches!(c.change, Change::Retire { .. }));
                if let Some(nonce) = cancel_rotation_nonce {
                    if rotation.map(|c| c.nonce) != Some(*nonce) {
                        return Err(
                            "vote switch cancellation does not name the pending rotation".into(),
                        );
                    }
                } else if let Some(rotation) = rotation {
                    if rotation.first_effective >= first_effective {
                        return Err("vote switch conflicts with a pending rotation".into());
                    }
                    epoch.apply(rotation, crate::FASTPAY_COMPACT_COMMITTEE_CAP)?;
                }
                if pending.iter().any(|c| {
                    matches!(c.change, Change::Retire { .. }) && first_effective > c.first_effective
                }) {
                    return Err("vote switch cannot postpone the pending activation".into());
                }
            }
            _ => {}
        }
        Ok(epoch)
    }

    /// Caller supplies the committed journal. A change in block H can first
    /// affect signatures in H+1. A past query never consults the current key file.
    pub fn epoch_at(
        &self,
        journal: &[ValidatorChange],
        height: u64,
    ) -> Result<ValidatorEpoch, String> {
        let mut epoch = ValidatorEpoch {
            number: 1,
            scheme: ACTIVE,
            members: self.validators.iter().map(|v| v.binding.clone()).collect(),
        };
        for change in effective_schedule(journal)
            .into_iter()
            .filter(|c| c.first_effective <= height)
        {
            epoch.apply(change, crate::FASTPAY_COMPACT_COMMITTEE_CAP)?;
        }
        Ok(epoch)
    }
}

/// Superseded pending rows stay in the authenticated history. Removing a
/// pending row cannot change a committee that already signed a block.
pub fn effective_schedule(journal: &[ValidatorChange]) -> Vec<&ValidatorChange> {
    let mut rows: Vec<&ValidatorChange> = Vec::new();
    for change in journal {
        if let Change::Retire {
            cancel_rotation_nonce,
            ..
        } = &change.change
        {
            rows.retain(|row| {
                Some(row.nonce) != *cancel_rotation_nonce
                    && !matches!(row.change, Change::Retire { .. })
            });
        }
        rows.push(change);
    }
    rows.sort_by_key(|row| row.first_effective);
    rows
}

fn proof_bytes(text: &str, size: usize) -> Result<Vec<u8>, String> {
    if text.len() != size * 2 {
        return Err("wrong proof or digest length".into());
    }
    let raw = hex_to_bytes(text).map_err(|e| e.to_string())?;
    if bytes_to_hex(&raw) != text {
        return Err("noncanonical hexadecimal encoding".into());
    }
    Ok(raw)
}

impl ValidatorChange {
    /// Ignore cancelled and superseded schedules when checking a release boundary.
    pub fn has_legacy_schedule(journal: &[Self], from: u64) -> bool {
        effective_schedule(journal)
            .iter()
            .any(|row| row.first_effective >= from && !row.governance.is_empty())
    }

    /// The genesis hash is computed by the verifier from its authenticated genesis.
    pub fn signing_body(&self, genesis_hash: &str) -> Result<Vec<u8>, String> {
        let mut msg = b"postfiat.validator.change.v2".to_vec();
        msg.extend(proof_bytes(genesis_hash, 48)?);
        msg.extend(self.nonce.to_be_bytes());
        msg.extend(self.first_effective.to_be_bytes());
        msg.extend(proof_bytes(&self.previous_roster, 48)?);
        match &self.change {
            Change::Admit { binding, .. } => {
                msg.extend([18, 0]);
                put_bytes(&mut msg, &binding.memberspec()?)?;
            }
            Change::Remove { validator_id } => {
                msg.extend([18, 2]);
                put_bytes(&mut msg, validator_id.as_bytes())?;
            }

            Change::Rotate {
                validator_id,
                new_vote_key,
            } => {
                msg.push(18);
                put_bytes(&mut msg, validator_id.as_bytes())?;
                msg.push(compact_scheme_tag(ACTIVE));
                put_bytes(&mut msg, &public_key(ACTIVE, new_vote_key)?)?;
            }
            Change::Retire {
                readiness_digest,
                cancel_rotation_nonce,
            } => {
                msg.push(19);
                if let Some(nonce) = cancel_rotation_nonce {
                    msg.extend_from_slice(b"cancel-pending-roster");
                    msg.extend(nonce.to_be_bytes());
                }
                msg.push(compact_scheme_tag(ACTIVE));
                msg.push(compact_scheme_tag(EMERGENCY));
                msg.extend(proof_bytes(readiness_digest, 48)?);
            }
        }
        Ok(msg)
    }

    pub fn approval_message(&self, genesis_hash: &str, id: &str) -> Result<Vec<u8>, String> {
        let mut msg = self.signing_body(genesis_hash)?;
        for (scheme, proof) in [
            (ACTIVE, &self.replacement_proof),
            (EMERGENCY, &self.fallback_approval),
        ] {
            msg.push(u8::from(proof.is_some()));
            if let Some(p) = proof {
                put_bytes(&mut msg, &proof_bytes(p, scheme.signature_len())?)?;
            }
        }
        if let Change::Admit {
            vote_proof,
            emergency_proof,
            link_proof,
            ..
        } = &self.change
        {
            for (scheme, proof) in [
                (ACTIVE, vote_proof.as_ref()),
                (EMERGENCY, Some(emergency_proof)),
                (EMERGENCY, Some(link_proof)),
            ] {
                msg.push(u8::from(proof.is_some()));
                if let Some(proof) = proof {
                    put_bytes(&mut msg, &proof_bytes(proof, scheme.signature_len())?)?;
                }
            }
        }
        put_bytes(&mut msg, id.as_bytes())?;
        msg.push(compact_scheme_tag(EMERGENCY));
        Ok(msg)
    }

    pub fn check(
        &self,
        genesis: &Genesis,
        genesis_hash: &str,
        journal: &[Self],
        included: u64,
    ) -> Result<(), String> {
        self.check_with_nonce(
            genesis,
            genesis_hash,
            journal,
            included,
            journal.last().map_or(0, |change| change.nonce),
        )
    }

    pub fn check_with_nonce(
        &self,
        genesis: &Genesis,
        genesis_hash: &str,
        journal: &[Self],
        included: u64,
        last_nonce: u64,
    ) -> Result<(), String> {
        self.check_proofs(genesis, genesis_hash, journal, included, last_nonce)?;
        genesis
            .validator_profile
            .as_ref()
            .ok_or("missing validator profile")?
            .verify_approvals(&self.governance, |id| {
                self.approval_message(genesis_hash, id)
            })
    }

    /// Project the exact successor. The caller must separately verify authority.
    pub fn check_proofs(
        &self,
        genesis: &Genesis,
        genesis_hash: &str,
        journal: &[Self],
        included: u64,
        last_nonce: u64,
    ) -> Result<ValidatorEpoch, String> {
        let profile = genesis
            .validator_profile
            .as_ref()
            .ok_or("missing validator profile")?;
        let hash = genesis.root_account_hash.ok_or("missing chain hash")?;
        if self.first_effective <= included
            || included == 0
            || self.nonce
                != last_nonce
                    .checked_add(1)
                    .ok_or("validator nonce overflow")?
        {
            return Err("invalid validator change height or nonce".into());
        }
        let mut epoch =
            profile.epoch_before_change(journal, included, self.first_effective, &self.change)?;
        if (epoch.scheme != ACTIVE
            && matches!(self.change, Change::Retire { .. } | Change::Rotate { .. }))
            || self.previous_roster != bytes_to_hex(&epoch.digest(hash)?)
        {
            return Err("validator change does not match the active suite and roster".into());
        }
        let body = self.signing_body(genesis_hash)?;
        match &self.change {
            Change::Admit {
                binding,
                vote_proof,
                emergency_proof,
                link_proof,
            } => {
                if self.fallback_approval.is_some()
                    || self.replacement_proof.is_some()
                    || vote_proof.is_some() != (epoch.scheme == ACTIVE)
                    || binding.vote_key.is_empty() == (epoch.scheme == ACTIVE)
                {
                    return Err("admission slots differ from the effective voting suite".into());
                }
                let claimed = [&binding.vote_key, &binding.emergency_key, &binding.link_key];
                if claimed
                    .into_iter()
                    .filter(|k| !k.is_empty())
                    .any(|k| profile.key_was_registered(journal, k))
                {
                    return Err("admission key already registered".into());
                }
                for (slot, scheme, key, proof) in [
                    (0, ACTIVE, &binding.vote_key, vote_proof.as_ref()),
                    (2, EMERGENCY, &binding.emergency_key, Some(emergency_proof)),
                    (3, EMERGENCY, &binding.link_key, Some(link_proof)),
                ] {
                    if let Some(proof) = proof {
                        let mut message = body.clone();
                        message.push(slot);
                        signature::verify(
                            scheme,
                            &public_key(scheme, key)?,
                            REGISTRATION_CONTEXT,
                            &message,
                            &proof_bytes(proof, scheme.signature_len())?,
                        )
                        .map_err(|_| "invalid admission proof")?;
                    }
                }
            }
            Change::Remove { .. } => {
                if self.fallback_approval.is_some() || self.replacement_proof.is_some() {
                    return Err("unexpected key proof on removal".into());
                }
            }

            Change::Rotate {
                validator_id,
                new_vote_key,
            } => {
                if profile.key_was_registered(journal, new_vote_key) {
                    return Err("validator key already used".into());
                }
                let member = epoch
                    .members
                    .iter()
                    .find(|m| m.validator_id == *validator_id)
                    .ok_or("unknown validator")?;
                for (slot, scheme, key, proof) in [
                    (0, ACTIVE, new_vote_key, self.replacement_proof.as_ref()),
                    (
                        2,
                        EMERGENCY,
                        &member.emergency_key,
                        self.fallback_approval.as_ref(),
                    ),
                ] {
                    let mut msg = body.clone();
                    msg.push(slot);
                    let sig = proof_bytes(
                        proof.ok_or("missing validator change proof")?,
                        scheme.signature_len(),
                    )?;
                    signature::verify(
                        scheme,
                        &public_key(scheme, key)?,
                        REGISTRATION_CONTEXT,
                        &msg,
                        &sig,
                    )
                    .map_err(|_| "invalid validator change proof")?;
                }
            }
            Change::Retire {
                readiness_digest, ..
            } => {
                if self.replacement_proof.is_some() || self.fallback_approval.is_some() {
                    return Err("unexpected registration proof on suite retirement".into());
                }
                let target = roster_digest(hash, EMERGENCY, &epoch.members)?;
                if *readiness_digest != bytes_to_hex(&target) {
                    return Err("emergency roster readiness commitment mismatch".into());
                }
            }
        }
        // An admission is judged by the rules at the height it takes effect.
        epoch.apply(
            self,
            genesis
                .fastpay_profile_rules_at(self.first_effective)
                .committee_cap(),
        )?;
        epoch.digest(hash)?;
        Ok(epoch)
    }
}

impl ValidatorGenesis {
    /// A council-approved admission identifies the holder of a link key for
    /// certified-history reads even before the reader replays the admission.
    pub fn verify_catch_up_admission(
        &self,
        genesis_hash: &str,
        change: &ValidatorChange,
        signer: &str,
        key: &str,
    ) -> Result<(), String> {
        let Change::Admit { binding, .. } = &change.change else {
            return Err("catch-up identity requires a council admission".into());
        };
        if binding.validator_id != signer || binding.link_key != key {
            return Err("catch-up admission differs from the sender's link identity".into());
        }
        self.verify_approvals(&change.governance, |member| {
            change.approval_message(genesis_hash, member)
        })
    }

    fn key_was_registered(&self, journal: &[ValidatorChange], key: &str) -> bool {
        let contains = |binding: &ValidatorBinding| {
            [&binding.vote_key, &binding.emergency_key, &binding.link_key]
                .into_iter()
                .any(|registered| registered == key)
        };
        self.governance
            .iter()
            .any(|member| member.public_key == key)
            || self
                .validators
                .iter()
                .any(|member| contains(&member.binding))
            || journal.iter().any(|c| match &c.change {
                Change::Rotate { new_vote_key, .. } => new_vote_key == key,
                Change::Admit { binding, .. } => contains(binding),
                _ => false,
            })
    }

    fn verify_approvals(
        &self,
        approvals: &[Approval],
        message: impl Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        if approvals.len() < usize::from(self.governance_threshold)
            || approvals.len() > self.governance.len()
            || approvals.windows(2).any(|w| w[0].position >= w[1].position)
        {
            return Err("invalid governance quorum".into());
        }
        for approval in approvals {
            let member = self
                .governance
                .get(usize::from(approval.position))
                .ok_or("unknown governance signer")?;
            let msg = message(&member.member_id)?;
            signature::verify(
                EMERGENCY,
                &public_key(EMERGENCY, &member.public_key)?,
                GOVERNANCE_CONTEXT,
                &msg,
                &proof_bytes(&approval.signature, EMERGENCY.signature_len())?,
            )
            .map_err(|_| "invalid governance approval")?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GovernanceBatchApproval {
    pub nonce: u64,
    pub inclusion_height: u64,
    pub signatures: Vec<Approval>,
}

impl GovernanceBatchApproval {
    pub fn signing_message(
        &self,
        genesis: &Genesis,
        genesis_hash: &str,
        batch: &crate::GovernanceActionBatch,
        member: &str,
    ) -> Result<Vec<u8>, String> {
        let mut unsigned = batch.clone();
        unsigned.profile_approval = None;
        let hash = genesis
            .root_account_hash
            .ok_or("missing governance profile")?;
        let payload = serde_json::to_vec(&unsigned).map_err(|e| e.to_string())?;
        let mut msg = b"postfiat.governance.batch.v2".to_vec();
        msg.extend(proof_bytes(genesis_hash, 48)?);
        msg.extend(self.nonce.to_be_bytes());
        msg.extend(self.inclusion_height.to_be_bytes());
        msg.extend(hash.digest(&[&payload]));
        put_bytes(&mut msg, member.as_bytes())?;
        msg.push(compact_scheme_tag(EMERGENCY));
        Ok(msg)
    }
}

/// The council authorizes ordinary governance batches. Profile roster changes
/// use their own nonce, roster digest and authorization rules.
pub fn check_batch_roster_domain(
    genesis: &Genesis,
    batch: &crate::GovernanceActionBatch,
) -> Result<(), String> {
    if genesis.validator_profile.is_some()
        && (!batch.validator_registry_updates.is_empty()
            || !batch.cobalt_authority_transitions.is_empty()
            || batch
                .amendments
                .iter()
                .any(|amendment| amendment.kind == crate::GOVERNANCE_KIND_VALIDATOR_SET))
    {
        return Err("profile validator roster requires a validator change".into());
    }
    Ok(())
}

pub fn verify_batch_approval(
    genesis: &Genesis,
    genesis_hash: &str,
    state: &crate::GovernanceState,
    batch: &crate::GovernanceActionBatch,
    height: u64,
) -> Result<(), String> {
    check_batch_roster_domain(genesis, batch)?;
    match (&genesis.validator_profile, &batch.profile_approval) {
        (None, None) => Ok(()),
        (Some(profile), Some(witness)) if batch.validator_change.is_none() => {
            if height == 0
                || witness.inclusion_height != height
                || Some(witness.nonce) != state.profile_governance_nonce.checked_add(1)
            {
                return Err("governance batch nonce or inclusion height mismatch".into());
            }
            profile.verify_approvals(&witness.signatures, |member| {
                witness.signing_message(genesis, genesis_hash, batch, member)
            })
        }
        _ => Err("governance approval differs from the genesis profile".into()),
    }
}
