//! The signed record is independent of the proposer, voting subset and tip.
use super::*;
use postfiat_types::validator_profile::{Approval, ValidatorEpoch, ACTIVE};

// Compiled release manifest. Seats are in the exact epoch order.
#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Pins {
    chain: String,
    genesis: String,
    switch: u64,
    seats: Vec<(String, String)>,
}

#[cfg(test)]
thread_local! {
    static FIXTURE: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
pub(crate) fn test_keys(
    ids: &[String],
) -> Vec<postfiat_crypto_provider::signature::SignatureKeyPair> {
    let keys = ids
        .iter()
        .map(|_| postfiat_crypto_provider::signature::keygen(ACTIVE).unwrap())
        .collect::<Vec<_>>();
    FIXTURE.replace(
        ids.iter()
            .cloned()
            .zip(keys.iter().map(|k| bytes_to_hex(&k.public_key)))
            .collect(),
    );
    keys
}

impl Pins {
    fn read(chain: &str, genesis: &str, switch: u64) -> io::Result<Self> {
        #[cfg(test)]
        if let Some(seats) = FIXTURE.with(|v| (!v.borrow().is_empty()).then(|| v.borrow().clone()))
        {
            return Ok(Self {
                chain: chain.into(),
                genesis: genesis.into(),
                switch,
                seats,
            });
        }
        let pins: Self = serde_json::from_str(include_str!("policy-keys.json"))?;
        if pins.chain != chain || pins.genesis != genesis || pins.switch != switch || switch == 0 {
            return Err(invalid_data("wrong policy release"));
        }
        Ok(pins)
    }

    fn digest(&self) -> io::Result<String> {
        Ok(hash_hex(
            "postfiat.policy.keys.v2",
            &serde_json::to_vec(self)?,
        ))
    }

    fn validate(&self, epoch: &ValidatorEpoch) -> io::Result<()> {
        let mut used = epoch
            .members
            .iter()
            .flat_map(|m| [&m.vote_key, &m.link_key, &m.emergency_key])
            .collect::<BTreeSet<_>>();
        if self.seats.len() != epoch.members.len() || epoch.scheme != ACTIVE || self.seats.len() < 4
        {
            return Err(invalid_data("policy seats differ from epoch"));
        }
        for ((id, key), member) in self.seats.iter().zip(&epoch.members) {
            let raw = hex_to_bytes(key).map_err(invalid_data)?;
            if id != &member.validator_id
                || bytes_to_hex(&raw) != *key
                || !used.insert(key)
                || postfiat_crypto_provider::signature::validate_public_key(ACTIVE, &raw).is_err()
            {
                return Err(invalid_data("invalid or reused policy key"));
            }
        }
        Ok(())
    }
}

pub fn policy_digest(g: &Genesis, switch: u64, epoch: &ValidatorEpoch) -> io::Result<String> {
    let pins = Pins::read(&g.chain_id, &genesis_hash(g), switch)?;
    pins.validate(epoch)?;
    pins.digest()
}

pub const POLICY: &[u8] = b"postfiat.governance.v2";
pub const RELEASE: &[u8] = b"postfiat.release.v2";

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Statement {
    pub chain: String,
    pub genesis: String,
    pub protocol: u32,
    pub switch: u64,
    pub epoch: u64,
    pub policy_keys: String,
    pub roster: String,
    pub ancestor_height: u64,
    pub ancestor: String,
    pub action: Action,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "role", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    Execute {
        nonce: u64,
        terms: String,
        reference: Option<String>,
        first: u64,
        last: u64,
    },
    Release {
        source: String,
        binary: String,
        operator: String,
        timing: String,
    },
}

fn put(out: &mut Vec<u8>, value: &[u8]) -> io::Result<()> {
    out.extend(
        u32::try_from(value.len())
            .map_err(invalid_data)?
            .to_be_bytes(),
    );
    out.extend(value);
    Ok(())
}

fn digest(hex: &str) -> io::Result<Vec<u8>> {
    if hex.len() != 96
        || hex
            .bytes()
            .any(|b| !b.is_ascii_hexdigit() || b.is_ascii_uppercase())
    {
        return Err(invalid_data("expected a canonical 48-byte digest"));
    }
    hex_to_bytes(hex).map_err(invalid_data)
}

impl Statement {
    fn pins(&self) -> io::Result<Pins> {
        let pins = Pins::read(&self.chain, &self.genesis, self.switch)?;
        if pins.digest()? != self.policy_keys {
            return Err(invalid_data("incorrect policy roster digest"));
        }
        Ok(pins)
    }

    pub fn signing_key(&self, position: u16, id: &str) -> io::Result<Vec<u8>> {
        let pins = self.pins()?;
        let (_, key) = pins
            .seats
            .get(usize::from(position))
            .filter(|(name, _)| name == id)
            .ok_or_else(|| invalid_data("incorrect policy seat"))?;
        hex_to_bytes(key).map_err(invalid_data)
    }

    pub fn context(&self) -> &'static [u8] {
        match self.action {
            Action::Execute { .. } => POLICY,
            Action::Release { .. } => RELEASE,
        }
    }

    pub fn message(&self, position: u16, member: &str) -> io::Result<Vec<u8>> {
        if self.switch == 0
            || self.ancestor_height >= self.switch
            || self.chain.is_empty()
            || member.is_empty()
        {
            return Err(invalid_data("invalid release domain"));
        }
        let mut out = self.context().to_vec();
        put(&mut out, self.chain.as_bytes())?;
        out.extend(digest(&self.genesis)?);
        out.extend(u64::from(self.protocol).to_be_bytes());
        out.extend(self.switch.to_be_bytes());
        out.push(1); // PolicyOnly
        out.extend(self.epoch.to_be_bytes());
        out.extend(digest(&self.roster)?);
        out.extend(digest(&self.policy_keys)?);
        out.extend(self.ancestor_height.to_be_bytes());
        out.extend(digest(&self.ancestor)?);
        match &self.action {
            Action::Execute {
                nonce,
                terms,
                reference,
                first,
                last,
            } => {
                if *nonce == 0
                    || *first < self.switch
                    || last < first
                    || self.ancestor_height != self.switch - 1
                {
                    return Err(invalid_data("invalid decision nonce or window"));
                }
                out.extend(nonce.to_be_bytes());
                out.push(1);
                out.extend(digest(terms)?);
                out.push(u8::from(reference.is_some()));
                if let Some(r) = reference {
                    out.extend(digest(r)?);
                }
                out.extend(first.to_be_bytes());
                out.extend(last.to_be_bytes());
            }
            Action::Release {
                source,
                binary,
                operator,
                timing,
            } => {
                out.push(2);
                for pin in [source, binary, operator, timing] {
                    out.extend(digest(pin)?);
                }
            }
        }
        out.extend(u64::from(position).to_be_bytes());
        put(&mut out, member.as_bytes())?;
        Ok(out)
    }

    pub fn verify(&self, epoch: &ValidatorEpoch, votes: &[Approval]) -> io::Result<Vec<String>> {
        let n = epoch.members.len();
        if epoch.scheme != ACTIVE
            || n < 4
            || votes.len() != bft_quorum_threshold(n).map_err(invalid_data)?
            || votes.windows(2).any(|p| p[0].position >= p[1].position)
        {
            return Err(invalid_data("invalid validator decision quorum"));
        }
        let pins = self.pins()?;
        pins.validate(epoch)?;
        let mut support = Vec::new();
        for vote in votes {
            let member = epoch
                .members
                .get(usize::from(vote.position))
                .ok_or_else(|| invalid_data("unknown voter"))?;
            if vote.signature.len() != 2 * ACTIVE.signature_len()
                || vote.signature.bytes().any(|b| b.is_ascii_uppercase())
            {
                return Err(invalid_data("invalid vote encoding"));
            }
            postfiat_crypto_provider::signature::verify(
                ACTIVE,
                &hex_to_bytes(&pins.seats[usize::from(vote.position)].1).map_err(invalid_data)?,
                self.context(),
                &self.message(vote.position, &member.validator_id)?,
                &hex_to_bytes(&vote.signature).map_err(invalid_data)?,
            )
            .map_err(|_| invalid_data("invalid validator decision signature"))?;
            support.push(member.validator_id.clone());
        }
        Ok(support)
    }
}

fn actions(b: &mut GovernanceActionBatch) -> impl Iterator<Item = &mut GovernanceAmendment> {
    b.amendments
        .iter_mut()
        .chain(
            b.fastpay_recovery_bootstraps
                .iter_mut()
                .map(|v| &mut v.amendment),
        )
        .chain(b.fastswap_bootstraps.iter_mut().map(|v| &mut v.amendment))
        .chain(
            b.vault_bridge_route_profile_activations
                .iter_mut()
                .map(|v| &mut v.amendment),
        )
}

/// Commit the typed payload and proofs, stripping the derived certificate and receipt ids.
fn terms(g: &Genesis, b: &GovernanceActionBatch) -> io::Result<String> {
    let mut body = b.clone();
    body.validator_decision_v2 = None;
    body.batch_id.clear();
    for a in actions(&mut body) {
        a.amendment_id.clear();
        a.instance_id.clear();
        a.proposal_id.clear();
        a.certificate_id.clear();
        a.proposer.clear();
        a.validators.clear();
        a.support.clear();
        a.votes.clear();
        a.quorum = 0;
    }
    let hash = g
        .root_account_hash
        .ok_or_else(|| invalid_data("missing chain hash"))?;
    Ok(bytes_to_hex(&hash.digest(&[
        b"postfiat.policy.terms.v2",
        &serde_json::to_vec(&body)?,
    ])))
}

pub fn statement(
    g: &Genesis,
    s: &GovernanceState,
    b: &GovernanceActionBatch,
    height: u64,
    parent: &str,
) -> io::Result<Statement> {
    let switch =
        cobalt_authority::release_height(g).ok_or_else(|| invalid_data("policy disabled"))?;
    let v = b
        .validator_decision_v2
        .as_ref()
        .ok_or_else(|| invalid_data("missing validator decision"))?;
    let (anchor, anchor_height) = match &s.policy_cutover {
        Some(c) => (
            c.parent.as_str(),
            c.height
                .checked_sub(1)
                .ok_or_else(|| invalid_data("invalid anchor"))?,
        ),
        None if height == switch => (parent, switch - 1),
        _ => return Err(invalid_data("missing finalized policy ancestor")),
    };
    if v.ancestor != anchor
        || anchor_height != switch - 1
        || !(v.first..=v.last).contains(&height)
        || s.profile_governance_nonce.checked_add(1) != Some(v.nonce)
        || b.validator_change.is_some()
        || b.validator_decision_v1.is_some()
        || b.profile_approval.is_some()
        || !b.validator_registry_updates.is_empty()
        || !b.cobalt_authority_transitions.is_empty()
        || !b.governance_agent_dry_runs.is_empty()
        || b.root_approval.is_some()
        || b.amendments.iter().any(|a| {
            matches!(
                a.kind.as_str(),
                GOVERNANCE_KIND_AUTHORITY_MODE | GOVERNANCE_KIND_VALIDATOR_SET
            )
        })
        || handoff_count(b) != 1
    {
        return Err(invalid_data(
            "invalid policy decision scope, ancestor, nonce or window",
        ));
    }
    let epoch = cobalt_authority::effective_epoch(g, s, height).map_err(invalid_data)?;
    let hash = g
        .root_account_hash
        .ok_or_else(|| invalid_data("missing chain hash"))?;
    Ok(Statement {
        chain: g.chain_id.clone(),
        genesis: genesis_hash(g),
        protocol: g.protocol_version,
        switch,
        epoch: epoch.number,
        policy_keys: policy_digest(g, switch, &epoch)?,
        roster: bytes_to_hex(&epoch.digest(hash).map_err(invalid_data)?),
        ancestor_height: anchor_height,
        ancestor: anchor.into(),
        action: Action::Execute {
            nonce: v.nonce,
            terms: terms(g, b)?,
            reference: v.reference.clone(),
            first: v.first,
            last: v.last,
        },
    })
}

fn handoff_count(b: &GovernanceActionBatch) -> usize {
    crate::cobalt_handoff::governance_batch_action_count(b)
        - b.storage_commitment_activations.len()
        - b.storage_commitment_cancellations.len()
}

pub(super) fn verify(
    g: &Genesis,
    s: &GovernanceState,
    b: &GovernanceActionBatch,
    h: u64,
    parent: &str,
    registry: &ValidatorRegistry,
) -> io::Result<()> {
    let statement = statement(g, s, b, h, parent)?;
    let v = b.validator_decision_v2.as_ref().unwrap();
    let epoch = cobalt_authority::effective_epoch(g, s, h).map_err(invalid_data)?;
    let support = statement.verify(&epoch, &v.approvals)?;
    let mut checked = b.clone();
    for a in actions(&mut checked) {
        if a.quorum != support.len()
            || a.support.len() != support.len()
            || support.iter().any(|id| !a.support.contains(id))
            || !a.signed_authorizations.is_empty()
            || a.validators != active_validator_ids(s)?
            || matches!(
                a.kind.as_str(),
                GOVERNANCE_KIND_AUTHORITY_MODE | GOVERNANCE_KIND_VALIDATOR_SET
            )
        {
            return Err(invalid_data(
                "policy evidence must match the verified voters",
            ));
        }
    }
    consensus_artifacts::verify_policy(g, s, registry, b, h, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::signature::{keygen, sign};
    use postfiat_types::validator_profile::{ValidatorBinding, EMERGENCY};

    #[test]
    fn exact_policy_cover_and_domains() {
        let keys = (0..25).map(|_| keygen(ACTIVE).unwrap()).collect::<Vec<_>>();
        let mut epoch = ValidatorEpoch {
            scheme: ACTIVE,
            number: 1,
            members: keys
                .iter()
                .enumerate()
                .map(|(i, k)| ValidatorBinding {
                    validator_id: i.to_string(),
                    vote_key: bytes_to_hex(&k.public_key),
                    link_key: String::new(),
                    emergency_key: String::new(),
                })
                .collect(),
        };
        let hot = keys;
        let keys = test_keys(
            &epoch
                .members
                .iter()
                .map(|m| m.validator_id.clone())
                .collect::<Vec<_>>(),
        );
        let mut statement = Statement {
            policy_keys: Pins::read("fixture", &"ab".repeat(48), 10)
                .unwrap()
                .digest()
                .unwrap(),
            chain: "fixture".into(),
            genesis: "ab".repeat(48),
            protocol: 1,
            switch: 10,
            epoch: 1,
            roster: "11".repeat(48),
            ancestor_height: 9,
            ancestor: "12".repeat(48),
            action: Action::Execute {
                nonce: 2,
                terms: "13".repeat(48),
                reference: None,
                first: 12,
                last: 29,
            },
        };
        let mut votes = keys
            .iter()
            .enumerate()
            .map(|(i, k)| Approval {
                position: i as u16,
                signature: bytes_to_hex(
                    &sign(
                        ACTIVE,
                        &k.private_key,
                        POLICY,
                        &statement.message(i as u16, &i.to_string()).unwrap(),
                    )
                    .unwrap(),
                ),
            })
            .collect::<Vec<_>>();
        for count in [16, 17, 18] {
            assert_eq!(
                statement.verify(&epoch, &votes[..count]).is_ok(),
                count == 17
            );
        }
        votes.truncate(17);
        let mut wrong = votes.clone();
        wrong[0].signature = bytes_to_hex(
            &sign(
                ACTIVE,
                &hot[0].private_key,
                POLICY,
                &statement.message(0, "0").unwrap(),
            )
            .unwrap(),
        );
        assert!(
            statement.verify(&epoch, &wrong).is_err(),
            "block vote must be refused"
        );
        let original = epoch.members[1].vote_key.clone();
        epoch.members[1].vote_key = bytes_to_hex(&keys[0].public_key);
        assert!(
            statement.verify(&epoch, &votes).is_err(),
            "shared key must be refused"
        );
        epoch.members[1].vote_key = original;
        epoch.scheme = EMERGENCY;
        assert!(statement.verify(&epoch, &votes).is_err());
        epoch.scheme = ACTIVE;
        votes[1].position = 0;
        assert!(statement.verify(&epoch, &votes).is_err());
        votes[1].position = 1;
        if let Action::Execute { ref mut last, .. } = statement.action {
            *last += 1;
        }
        assert!(statement.verify(&epoch, &votes).is_err());
        for context in [POLICY, RELEASE, b"postfiat-l1-v2/validator-decision/v1"] {
            assert_eq!(validator_signer_key_for_context(context), None);
        }
    }
}
