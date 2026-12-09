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

/// The finalized ledger's state-file size, measured once for each tip.
struct MeasuredState {
    data_dir: std::path::PathBuf,
    tip: (u64, String, String),
    // `None` on the keyed engine, which stores rows and has no such bound.
    bytes: Option<u64>,
}

static MEASURED: std::sync::Mutex<Option<MeasuredState>> = std::sync::Mutex::new(None);

#[cfg(test)]
thread_local! {
    static STATE_FILE_LIMIT: std::cell::Cell<u64> =
        const { std::cell::Cell::new(postfiat_storage::MAX_STATE_FILE_BYTES) };
}

fn state_file_limit() -> u64 {
    #[cfg(test)]
    return STATE_FILE_LIMIT.with(std::cell::Cell::get);
    #[cfg(not(test))]
    postfiat_storage::MAX_STATE_FILE_BYTES
}

/// The state-file size of the finalized ledger when it has entered the
/// headroom below the whole-ledger bound that `proposal_root` enforces.
///
/// On this profile every block encodes the whole ledger. A block whose
/// post-state passes the bound has no proposal root, and with the growth
/// already queued every later block fails the same way. Admission and
/// proposal selection therefore stop growing the state while empty,
/// heartbeat and state-shrinking blocks can still be built. This is local
/// policy only: block validity and every root are unchanged.
///
/// The size is counted once for each finalized tip, with no allocation.
/// Every admission and proposal on that tip reuses the result. The genesis
/// is read only for that one measurement when the caller has none.
pub(crate) fn exhausted_state_file_bytes(
    store: &NodeStore,
    genesis: Option<&Genesis>,
) -> io::Result<Option<u64>> {
    let tip = store.read_chain_tip()?;
    let tip = (tip.height, tip.block_hash, tip.state_root);
    let cached = MEASURED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .filter(|m| m.data_dir == store.data_dir() && m.tip == tip)
        .map(|m| m.bytes);
    let bytes = match cached {
        Some(bytes) => bytes,
        None => {
            let engine = match genesis {
                Some(genesis) => genesis.ledger_engine_activation_height.is_some(),
                None => store
                    .read_genesis()?
                    .ledger_engine_activation_height
                    .is_some(),
            };
            let bytes = if engine {
                None
            } else {
                Some(postfiat_storage::ledger_state_file_bytes(
                    &*store.read_block_ledger()?,
                )?)
            };
            *MEASURED.lock().unwrap_or_else(|e| e.into_inner()) = Some(MeasuredState {
                data_dir: store.data_dir().to_path_buf(),
                tip,
                bytes,
            });
            bytes
        }
    };
    Ok(bytes.filter(|bytes| {
        postfiat_storage::state_growth_headroom_exhausted(*bytes, state_file_limit())
    }))
}

/// The admission refusal for a new transaction while the headroom is spent.
/// A measurement failure does not refuse: proposal selection checks again.
pub(crate) fn admission_state_growth_refusal(
    data_dir: &Path,
) -> Option<(io::ErrorKind, &'static str, String)> {
    let bytes = exhausted_state_file_bytes(&NodeStore::new(data_dir), None).ok()??;
    Some((
        io::ErrorKind::InvalidInput,
        "state_size_limit",
        format!(
            "ledger state is {bytes} bytes, inside the growth headroom of the {} byte state limit; \
             new transactions are refused until the state shrinks",
            state_file_limit()
        ),
    ))
}

/// Whether a selected batch may not be proposed: the headroom is spent
/// (`exhausted` is the finalized size) and executing the batch grows the state.
pub(crate) fn batch_grows_exhausted_state(
    exhausted: Option<u64>,
    post_state: &LedgerState,
) -> io::Result<bool> {
    match exhausted {
        Some(finalized) => Ok(postfiat_storage::ledger_state_file_bytes(post_state)? > finalized),
        None => Ok(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_state_file_limit<T>(limit: u64, run: impl FnOnce() -> T) -> T {
        STATE_FILE_LIMIT.with(|cell| cell.set(limit));
        let result = run();
        STATE_FILE_LIMIT.with(|cell| cell.set(postfiat_storage::MAX_STATE_FILE_BYTES));
        result
    }

    fn batch(data_dir: &Path, name: &str) -> io::Result<TransactionBatch> {
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.to_path_buf(),
            batch_file: data_dir.join(name),
            max_transactions: 8,
        })
    }

    fn pay_new_account(data_dir: &Path) -> io::Result<MempoolEntry> {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.to_path_buf(),
            key_file: None,
            to: create_dev_key_file().expect("key").address,
            amount: 1_000,
        })
    }

    #[test]
    fn headroom_is_an_eighth_of_a_small_limit_and_32_mib_of_the_real_one() {
        use postfiat_storage::{
            state_growth_headroom_exhausted as exhausted, MAX_STATE_FILE_BYTES as MAX,
            STATE_GROWTH_HEADROOM_BYTES as HEADROOM,
        };
        assert!(!exhausted(0, MAX));
        assert!(!exhausted(MAX - HEADROOM, MAX));
        assert!(exhausted(MAX - HEADROOM + 1, MAX));
        assert!(exhausted(MAX, MAX));
        assert!(!exhausted(700, 800));
        assert!(exhausted(701, 800));
    }

    /// Near the cap, admission and proposal selection refuse state growth
    /// while the chain keeps producing blocks. Without the guard the growing
    /// block has no proposal root and block production halts for good.
    #[test]
    fn block_state_work_refuses_state_growth_near_the_cap_without_halting() {
        let dir = tempfile::tempdir().expect("tempdir");
        let data_dir = dir.path().join("node");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: "postfiat-state-cap-test".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");

        // Far from the cap a payment that creates an account is admitted,
        // proposed and applied, and it grows the state.
        let empty = postfiat_storage::ledger_state_file_bytes(&store.read_ledger().expect("ledger"))
            .expect("size");
        assert_eq!(exhausted_state_file_bytes(&store, Some(&genesis)).unwrap(), None);
        pay_new_account(&data_dir).expect("admission far from the cap");
        batch(&data_dir, "grow.batch.json").expect("proposal far from the cap");
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.clone(),
            batch_file: data_dir.join("grow.batch.json"),
            certificate_file: None,
        })
        .expect("apply");
        assert!(receipts.iter().all(|receipt| receipt.accepted));
        let ledger = store.read_ledger().expect("ledger");
        let grown = postfiat_storage::ledger_state_file_bytes(&ledger).expect("size");
        assert!(grown > empty, "creating an account grows the state");
        assert_eq!(
            grown,
            serde_json::to_vec_pretty(&ledger).unwrap().len() as u64
                + postfiat_storage::integrity::FILE_MAC_MARKER.len() as u64
                + 2 * postfiat_storage::integrity::MAC_BYTES as u64
                + 2,
            "the counted size is the exact bounded encoding"
        );

        // Queue one more growing payment while there is room, then let the
        // cap close in: the finalized state is inside the headroom.
        let queued = pay_new_account(&data_dir).expect("admission far from the cap");
        let limit = grown + grown / 16;
        with_state_file_limit(limit, || {
            assert_eq!(
                exhausted_state_file_bytes(&store, Some(&genesis)).unwrap(),
                Some(grown)
            );
            assert!(grown <= limit, "the finalized state itself still fits");

            // Admission refuses new growth with a code, before signing costs.
            let error = pay_new_account(&data_dir).expect_err("admission near the cap");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains("growth headroom"), "{error}");
            let (_, code, _) = admission_state_growth_refusal(&data_dir).expect("refusal");
            assert_eq!(code, "state_size_limit");

            // Proposal selection drops the queued growth instead of building
            // a block. `NotFound` is what the validator loop answers with a
            // heartbeat block, so the chain does not halt.
            let error = batch(&data_dir, "refused.batch.json").expect_err("growth near the cap");
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            assert!(error.to_string().contains("growth headroom"), "{error}");
            assert!(!data_dir.join("refused.batch.json").exists());
            let mempool = store.read_mempool().expect("mempool");
            assert!(mempool.pending.iter().all(|entry| entry.tx_id != queued.tx_id));
            assert!(mempool.is_empty());

            // A batch that does not grow the state is still proposable, and
            // the state the guard protected still has a proposal root.
            assert!(!batch_grows_exhausted_state(Some(grown), &ledger).unwrap());
            assert!(!batch_grows_exhausted_state(Some(grown), &LedgerState::empty()).unwrap());
            let mut larger = ledger.clone();
            larger.collected_private_fees.insert("fee".into(), 7);
            assert!(batch_grows_exhausted_state(Some(grown), &larger).unwrap());
            assert!(!batch_grows_exhausted_state(None, &larger).unwrap());
        });

        // The state the guard kept is unchanged and the chain is at the same tip.
        assert_eq!(store.read_ledger().expect("ledger"), ledger);
        // With the cap lifted the same node admits and proposes growth again.
        pay_new_account(&data_dir).expect("admission after the cap is lifted");
        batch(&data_dir, "again.batch.json").expect("proposal after the cap is lifted");
    }
}
