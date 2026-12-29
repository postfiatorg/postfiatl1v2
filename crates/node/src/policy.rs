//! The signed record is independent of the proposer, voting subset and tip.
use super::*;
use postfiat_types::RouteAction;
pub mod payout;
pub mod renewal;
pub const PAYOUT: &[u8] = b"postfiat.solana.paid.v1";
pub const RENEWAL: &[u8] = b"postfiat.solana.renew.v1";

fn route(b: &GovernanceActionBatch) -> Option<&RouteAction> {
    b.validator_decision_v2
        .as_ref()
        .and_then(|v| v.route_action.as_ref())
}
pub fn automatic(b: &GovernanceActionBatch) -> bool {
    matches!(
        route(b),
        Some(RouteAction::Renew | RouteAction::RecordPayouts)
    )
}
pub(super) fn disables(b: &GovernanceActionBatch) -> bool {
    matches!(
        route(b),
        Some(RouteAction::DisableRenewal | RouteAction::DisablePayouts)
    )
}
use postfiat_types::validator_profile::{Approval, ValidatorEpoch, ACTIVE};

pub fn check_bridge(g: &Genesis, h: u64) -> io::Result<()> {
    if cobalt_authority::active(g, h) {
        return Err(invalid_data(
            "raw bridge batch must be refused under validator policy",
        ));
    }
    Ok(())
}

pub fn check_bridge_at_tip(dir: &Path) -> io::Result<()> {
    let store = NodeStore::new(dir);
    let g = store.read_genesis()?;
    if cobalt_authority::release_height(&g).is_some() {
        check_bridge(&g, next_block_height_from_chain_tip(&store, &g)?)?;
    }
    Ok(())
}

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

// The engine folds checkpoint segments on its own Rayon pool. Match the
// compiled manifest there even when a test supplies a thread-local release.
#[cfg(all(test, feature = "keyed-ledger"))]
#[derive(Clone)]
pub(crate) struct TestManifest {
    release: Option<u64>,
    joint: bool,
    policy: Option<u64>,
    seats: Vec<(String, String)>,
    #[cfg(feature = "new-devnet-accounts")]
    filed: Option<u64>,
}

#[cfg(all(test, feature = "keyed-ledger"))]
impl TestManifest {
    pub(crate) fn capture() -> Self {
        Self {
            release: cobalt_authority::TEST_RELEASE.get(),
            joint: cobalt_authority::TEST_JOINT.get(),
            policy: postfiat_types::validator_profile::POLICY_RELEASE_FOR_TESTS.get(),
            seats: FIXTURE.with_borrow(Clone::clone),
            #[cfg(feature = "new-devnet-accounts")]
            filed: crate::policy_cutover::fixture::FILED.get(),
        }
    }

    fn install(&self) {
        cobalt_authority::TEST_RELEASE.set(self.release);
        cobalt_authority::TEST_JOINT.set(self.joint);
        postfiat_types::validator_profile::POLICY_RELEASE_FOR_TESTS.set(self.policy);
        FIXTURE.replace(self.seats.clone());
        #[cfg(feature = "new-devnet-accounts")]
        crate::policy_cutover::fixture::FILED.set(self.filed);
    }

    pub(crate) fn run<T>(&self, verify: impl FnOnce() -> T) -> T {
        struct Restore(TestManifest);
        impl Drop for Restore {
            fn drop(&mut self) {
                self.0.install();
            }
        }
        let _previous = Restore(Self::capture());
        self.install();
        verify()
    }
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        route_action: Option<RouteAction>,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        recovery: Option<String>,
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

    pub fn release_seats(&self) -> io::Result<Vec<(String, String)>> {
        Ok(self.pins()?.seats)
    }

    pub fn fingerprints(&self, seats: &[(String, String)]) -> io::Result<String> {
        let pins = Pins {
            chain: self.chain.clone(),
            genesis: self.genesis.clone(),
            switch: self.switch,
            seats: seats.to_vec(),
        };
        if pins.digest()? != self.policy_keys || seats.is_empty() {
            return Err(invalid_data("wrong release key table"));
        }
        use sha2::{Digest, Sha256};
        Ok(seats
            .iter()
            .map(|(id, key)| format!("{id} {}", bytes_to_hex(&Sha256::digest(format!("{key}\n")))))
            .collect::<Vec<_>>()
            .join(", "))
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
            Action::Execute {
                route_action: Some(RouteAction::Renew),
                ..
            } => RENEWAL,
            Action::Execute {
                route_action: Some(RouteAction::RecordPayouts),
                ..
            } => PAYOUT,
            Action::Execute { .. } => POLICY,
            Action::Release { .. } => RELEASE,
        }
    }

    pub fn message(&self, position: u16, member: &str) -> io::Result<Vec<u8>> {
        if self.switch == 0
            || (self.ancestor_height >= self.switch)
                != matches!(
                    self.action,
                    Action::Release {
                        recovery: Some(_),
                        ..
                    }
                )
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
                route_action,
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
                out.push(match route_action {
                    None => 1,
                    Some(RouteAction::Renew) => 3,
                    Some(RouteAction::DisableRenewal) => 4,
                    Some(RouteAction::RecordPayouts) => 5,
                    Some(RouteAction::DisablePayouts) => 6,
                });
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
                recovery,
            } => {
                if let Some(manifest) = recovery {
                    out.push(7);
                    out.extend(digest(manifest)?);
                } else {
                    out.push(2);
                }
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
                &hex_to_bytes(if matches!(self.context(), RENEWAL | PAYOUT) {
                    &member.vote_key
                } else {
                    &pins.seats[usize::from(vote.position)].1
                })
                .map_err(invalid_data)?,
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

fn inclusion_height(kind: &str) -> bool {
    postfiat_types::solana_exit::is_decision(kind, true)
        || postfiat_types::external_lane_release_cap_amendment_lane(kind).is_some()
        || postfiat_types::external_lane_committee_amendment_parts(kind).is_some()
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
pub type Terms = (GovernanceActionBatch, Option<BridgeAction>);
pub fn normalized(b: &GovernanceActionBatch) -> Terms {
    let mut body = b.clone();
    body.validator_decision_v2 = None;
    body.batch_id.clear();
    if let Some(a) = &mut body.root_approval {
        a.inclusion_height = 0;
    }
    for r in &mut body.storage_commitment_activations {
        r.activation_id.clear();
        r.authorization_amendment_id.clear();
        r.scheduling_block_height = 0;
        r.pre_activation_finalized_height = 0;
        r.pre_activation_block_hash.clear();
        r.pre_activation_state_root.clear();
        r.pre_activation_ordered_count = 0;
        r.pre_activation_ordered_accumulator.clear();
    }
    for r in &mut body.storage_commitment_cancellations {
        r.cancellation_id.clear();
        r.authorization_amendment_id.clear();
        r.cancellation_height = 0;
    }
    let storage = !body.storage_commitment_activations.is_empty()
        || !body.storage_commitment_cancellations.is_empty();
    for a in actions(&mut body) {
        if storage {
            a.kind.clear();
            a.value = 0;
        }
        if inclusion_height(&a.kind) {
            a.activation_height = 0;
        }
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
    (body, bridge_control(b).cloned())
}

pub fn digest_terms(
    hash: postfiat_types::root_accounts::ChainHash,
    terms: &Terms,
) -> io::Result<String> {
    Ok(bytes_to_hex(&hash.digest(&[
        b"postfiat.policy.terms.v2",
        &serde_json::to_vec(terms)?,
    ])))
}

// A reference can only be spent on a dismissal or a fresh action in its
// own family. Membership and roster rows have no reissue path in this mode.
fn reissue(source: &str, b: &GovernanceActionBatch) -> bool {
    let account = b.root_approval.as_ref();
    match source {
        "scheduled_lane_control" => account.is_some_and(|a| a.lane_control.is_some()),
        "account_parameters" => account.is_some_and(|a| a.successor.is_some()),
        "everyday_retirement_height" => account.is_some_and(|a| a.retire_everyday_at.is_some()),
        "storage_commitment_activations" => b.storage_commitment_activations.len() == 1,
        "vault_bridge_route_profiles" => b.vault_bridge_route_profile_activations.len() == 1,
        "fastswap_bootstrap" | "fastswap_policy_snapshots" => b.fastswap_bootstraps.len() == 1,
        "fastpay_recovery_committees" | "fastpay_retirement" => {
            b.fastpay_recovery_bootstraps.len() == 1
        }
        "amendments" => {
            b.amendments.len() == 1
                && b.storage_commitment_activations.is_empty()
                && b.storage_commitment_cancellations.is_empty()
        }
        _ => false,
    }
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
    match route(b) {
        Some(RouteAction::RecordPayouts) => payout::validate(s, b)?,
        Some(_) => renewal::validate(g, s, b)?,
        None => {}
    }
    if v.ancestor != anchor
        || anchor_height != switch - 1
        || !(v.first..=v.last).contains(&height)
        || (!automatic(b) && s.profile_governance_nonce.checked_add(1) != Some(v.nonce))
        || matches!(bridge_control(b), Some(BridgeAction::Transfer(_)))
        || b.validator_change.is_some()
        || b.validator_decision_v1.is_some()
        || b.profile_approval.is_some()
        || !b.validator_registry_updates.is_empty()
        || !b.cobalt_authority_transitions.is_empty()
        || !b.governance_agent_dry_runs.is_empty()
        || b.root_approval.as_ref().is_some_and(|a| {
            !a.witnesses.is_empty()
                || a.next_roster.is_some()
                || a.cancel_roster_nonce.is_some()
                || a.roster_effective_height.is_some()
                || a.nonce != v.nonce
        })
        || b.amendments.iter().any(|a| {
            matches!(
                a.kind.as_str(),
                GOVERNANCE_KIND_AUTHORITY_MODE | GOVERNANCE_KIND_VALIDATOR_SET
            )
        })
        || (!dismissal(b) && route(b).is_none() && handoff_count(b) != 1)
        || v.reference.as_ref().is_some_and(|id| {
            s.policy_cutover
                .as_ref()
                .and_then(|c| c.pending.get(id))
                .is_none_or(|source| !dismissal(b) && !reissue(source, b))
        })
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
            route_action: v.route_action.clone(),
            nonce: v.nonce,
            terms: digest_terms(hash, &normalized(b))?,
            reference: v.reference.clone(),
            first: v.first,
            last: v.last,
        },
    })
}

pub(super) fn bridge_control(b: &GovernanceActionBatch) -> Option<&BridgeAction> {
    b.validator_decision_v2.as_ref()?.bridge_control.as_ref()
}
fn handoff_count(b: &GovernanceActionBatch) -> usize {
    crate::cobalt_handoff::governance_batch_action_count(b)
        + usize::from(bridge_control(b).is_some())
        - b.storage_commitment_activations.len()
        - b.storage_commitment_cancellations.len()
}

pub fn batch_id(g: &Genesis, b: &GovernanceActionBatch) -> io::Result<String> {
    let mut body = b.clone();
    body.batch_id.clear();
    consensus_artifacts::chain_bound_action_batch_id(
        g,
        "postfiat.policy.batch.v2",
        "governance",
        &body,
    )
}

pub(super) fn dismissal(b: &GovernanceActionBatch) -> bool {
    b.validator_decision_v2
        .as_ref()
        .is_some_and(|v| v.reference.is_some())
        && crate::cobalt_handoff::governance_batch_action_count(b) == 0
        && b.root_approval.is_none()
        && bridge_control(b).is_none()
}

/// Reconstruct all fields that depend on inclusion or the selected voters.
/// For storage, supply the freshly verified migration snapshot of S-1.
pub fn assemble(
    g: &Genesis,
    s: &GovernanceState,
    mut b: GovernanceActionBatch,
    h: u64,
    parent: &str,
    votes: Vec<Approval>,
) -> io::Result<GovernanceActionBatch> {
    let epoch = cobalt_authority::effective_epoch(g, s, h).map_err(invalid_data)?;
    let support = statement(g, s, &b, h, parent)?.verify(&epoch, &votes)?;
    b.validator_decision_v2.as_mut().unwrap().approvals = votes;
    if let Some(a) = &mut b.root_approval {
        a.inclusion_height = h;
    }
    if let [r] = b.storage_commitment_activations.as_mut_slice() {
        r.scheduling_block_height = h;
        r.pre_activation_finalized_height = h - 1;
        r.pre_activation_block_hash = parent.to_owned();
        r.activation_id = r.expected_activation_id().map_err(invalid_data)?;
        let a = b
            .amendments
            .first_mut()
            .ok_or_else(|| invalid_data("missing storage action"))?;
        a.kind = r.authorization_kind();
        a.value = u32::try_from(r.activation_height).map_err(invalid_data)?;
    }
    if let [r] = b.storage_commitment_cancellations.as_mut_slice() {
        r.cancellation_height = h;
        r.cancellation_id = r.expected_cancellation_id().map_err(invalid_data)?;
        let a = b
            .amendments
            .first_mut()
            .ok_or_else(|| invalid_data("missing storage cancellation"))?;
        a.kind = r.authorization_kind();
        a.value = u32::try_from(h).map_err(invalid_data)?;
    }
    let config = EssentialSubsetConfig {
        validators: active_validator_ids(s)?,
        quorum: support.len(),
    };
    for a in actions(&mut b) {
        let activation_height = if inclusion_height(&a.kind) {
            h
        } else {
            a.activation_height
        };
        *a = ratify_governance_amendment_with_lifecycle(
            &cobalt_domain(g),
            &config,
            &a.kind,
            a.value,
            support.clone(),
            GovernanceAmendmentLifecycle {
                activation_height,
                veto_until_height: a.veto_until_height,
                paused: a.paused,
            },
        )
        .map_err(invalid_data)?;
    }
    if let [a] = b.amendments.as_slice() {
        for r in &mut b.storage_commitment_activations {
            r.authorization_amendment_id = a.amendment_id.clone();
        }
        for r in &mut b.storage_commitment_cancellations {
            r.authorization_amendment_id = a.amendment_id.clone();
        }
    }
    b.batch_id = batch_id(g, &b)?;
    Ok(b)
}

pub(super) fn verify(
    g: &Genesis,
    s: &GovernanceState,
    b: &GovernanceActionBatch,
    h: u64,
    parent: &str,
    registry: &ValidatorRegistry,
) -> io::Result<()> {
    let v = b
        .validator_decision_v2
        .as_ref()
        .ok_or_else(|| invalid_data("missing validator decision"))?;
    if assemble(g, s, b.clone(), h, parent, v.approvals.clone())? != *b {
        return Err(invalid_data(
            "policy action differs from signed terms or derived evidence",
        ));
    }
    let domain = cobalt_domain(g);
    for a in &b.amendments {
        use postfiat_consensus_cobalt::{validate_signing_kind, AmendmentTiming};
        if validate_signing_kind(&domain, &a.kind, a.activation_height).map_err(invalid_data)?
            == AmendmentTiming::ValueHeight
            && a.value != 0
            && u64::from(a.value) <= h
        {
            return Err(invalid_data("elapsed policy schedule"));
        }
    }
    if b.root_approval.is_some() {
        crate::execution_actions::verify_account_governance(g, s, b, h).map_err(invalid_data)?;
    }
    consensus_artifacts::verify_policy(g, s, registry, b, h, true)
}

pub use crate::policy_cutover::project as project_tip;

/// Recheck the complete proposed batch against the operator's own finalized tip.
pub fn check_decision(
    g: &Genesis,
    s: &GovernanceState,
    b: &GovernanceActionBatch,
    h: u64,
    parent: &str,
) -> io::Result<Vec<String>> {
    cobalt_authority::verify_at(
        g,
        s,
        &ValidatorRegistry { validators: vec![] },
        b,
        h,
        parent,
    )?
    .ok_or_else(|| invalid_data("policy disabled"))?;
    let epoch = cobalt_authority::effective_epoch(g, s, h).map_err(invalid_data)?;
    Ok(b.validator_decision_v2
        .as_ref()
        .ok_or_else(|| invalid_data("missing validator decision"))?
        .approvals
        .iter()
        .map(|a| epoch.members[usize::from(a.position)].validator_id.clone())
        .collect())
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
                route_action: None,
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
        for context in [
            POLICY,
            RELEASE,
            RENEWAL,
            b"postfiat-l1-v2/validator-decision/v1",
        ] {
            assert_eq!(validator_signer_key_for_context(context), None);
        }
    }
}
