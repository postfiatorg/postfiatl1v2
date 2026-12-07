//! Only results of local execution enter this cache. Every root argument is
//! compared by value, including the ordered-history version. A peer's
//! proposal, signature or certificate can never seed an entry.
use super::*;

struct CheckedState {
    genesis: Genesis,
    governance: GovernanceState,
    ledger: postfiat_storage::PreparedLedger,
    shielded: ShieldedState,
    bridge: BridgeState,
    batches: Vec<String>,
    history: Option<postfiat_storage::OrderedHistoryCommitment>,
    root: String,
}

static CHECKED: std::sync::Mutex<Option<std::sync::Arc<CheckedState>>> =
    std::sync::Mutex::new(None);

struct State<'a> {
    genesis: &'a Genesis,
    governance: &'a GovernanceState,
    ledger: &'a LedgerState,
    shielded: &'a ShieldedState,
    bridge: &'a BridgeState,
    batches: &'a [String],
    history: Option<&'a postfiat_storage::OrderedHistoryCommitment>,
}

impl State<'_> {
    fn cached_root(&self, cached: Option<&CheckedState>) -> Option<String> {
        let cached = cached?;
        (cached.history.as_ref() == self.history
            && (self.history.is_some() || cached.batches == self.batches)
            && &cached.genesis == self.genesis
            && &cached.governance == self.governance
            && &cached.bridge == self.bridge
            && &cached.shielded == self.shielded
            && cached.ledger.ledger() == self.ledger)
            .then(|| cached.root.clone())
    }

    fn hash(&self) -> io::Result<String> {
        match self.history {
            Some(history) => replicated_state_root_v2(
                self.genesis,
                self.governance,
                self.ledger,
                history,
                self.shielded,
                self.bridge,
            ),
            None => replicated_state_root(
                self.genesis,
                self.governance,
                self.ledger,
                self.batches,
                self.shielded,
                self.bridge,
            ),
        }
    }
}

fn validate_domain_sizes(
    governance: &GovernanceState,
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<()> {
    postfiat_storage::validate_state_file_value_size("replicated governance state", governance)?;
    postfiat_storage::validate_state_file_value_size("replicated shielded state", shielded)?;
    postfiat_storage::validate_state_file_value_size("replicated bridge state", bridge)?;
    Ok(())
}

pub(super) fn proposal_root<T>(plan: &BlockProposalPlan<'_, T>) -> io::Result<String> {
    #[cfg(feature = "keyed-ledger")]
    if plan.genesis.ledger_engine_activation_height.is_some() {
        validate_domain_sizes(plan.governance, plan.shielded, plan.bridge)?;
        let history = plan
            .ordered_history
            .ok_or_else(|| io::Error::other("engine requires ordered history"))?;
        let wrapped = crate::keyed_ledger::runtime::preview(
            plan.genesis,
            plan.block_height,
            &plan.parent_hash,
            plan.ledger,
        )?;
        return crate::state_commitment::ordered_history_state_root(
            plan.genesis,
            plan.governance,
            plan.ledger,
            history,
            plan.shielded,
            plan.bridge,
            Some(&wrapped),
        );
    }
    let state = State {
        genesis: plan.genesis,
        governance: plan.governance,
        ledger: plan.ledger,
        shielded: plan.shielded,
        bridge: plan.bridge,
        batches: plan.ordered_batches,
        history: plan.ordered_history,
    };
    // Coalesce simultaneous rebuilds of this exact executed state.
    let mut entry = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(root) = state.cached_root(entry.as_deref()) {
        return Ok(root);
    }
    let ledger = postfiat_storage::PreparedLedger::new(plan.ledger)?;
    validate_domain_sizes(plan.governance, plan.shielded, plan.bridge)?;
    let root = state.hash()?;
    let checked = CheckedState {
        genesis: plan.genesis.clone(),
        governance: plan.governance.clone(),
        ledger,
        shielded: plan.shielded.clone(),
        bridge: plan.bridge.clone(),
        batches: plan.ordered_batches.to_vec(),
        history: plan.ordered_history.cloned(),
        root: root.clone(),
    };
    *entry = Some(std::sync::Arc::new(checked));
    Ok(root)
}

pub(super) fn commit_root<T>(
    plan: &OrderedCommitPlan<'_, T>,
    ordered_batches: &[String],
) -> io::Result<String> {
    #[cfg(feature = "keyed-ledger")]
    if plan.genesis.ledger_engine_activation_height.is_some() {
        validate_domain_sizes(plan.governance, plan.shielded, plan.bridge)?;
        let history = plan
            .ordered_history
            .ok_or_else(|| io::Error::other("engine requires ordered history"))?;
        let wrapped = crate::keyed_ledger::runtime::preview(
            plan.genesis,
            plan.block_height,
            &plan.parent_hash,
            plan.ledger,
        )?;
        return crate::state_commitment::ordered_history_state_root(
            plan.genesis,
            plan.governance,
            plan.ledger,
            history,
            plan.shielded,
            plan.bridge,
            Some(&wrapped),
        );
    }
    let state = State {
        genesis: plan.genesis,
        governance: plan.governance,
        ledger: plan.ledger,
        shielded: plan.shielded,
        bridge: plan.bridge,
        batches: ordered_batches,
        history: plan.ordered_history,
    };
    let entry = CHECKED.lock().unwrap_or_else(|e| e.into_inner());
    match state.cached_root(entry.as_deref()) {
        Some(root) => Ok(root),
        None => state.hash(),
    }
}

pub(super) fn with_prepared_ledger<T>(
    f: impl FnOnce(Option<&postfiat_storage::PreparedLedger>) -> T,
) -> T {
    let checked = CHECKED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    f(checked.as_deref().map(|state| &state.ledger))
}
