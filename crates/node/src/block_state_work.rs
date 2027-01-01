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

#[cfg(feature = "keyed-ledger")]
struct CheckedEngineState {
    genesis: Genesis,
    governance: GovernanceState,
    ledger: LedgerState,
    shielded: ShieldedState,
    bridge: BridgeState,
    history: postfiat_storage::OrderedHistoryCommitment,
    height: u64,
    parent: String,
    wrapped: [u8; 48],
    root: String,
}

#[cfg(feature = "keyed-ledger")]
impl State<'_> {
    fn engine_root(&self, height: u64, parent: &str, proposal: bool) -> io::Result<String> {
        static LAST: std::sync::Mutex<Option<std::sync::Arc<CheckedEngineState>>> =
            std::sync::Mutex::new(None);
        // Never hold the cache mutex while acquiring redb or the engine.
        let cached = LAST
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .filter(|entry| {
                entry.height == height
                    && entry.parent == parent
                    && Some(&entry.history) == self.history
                    && &entry.genesis == self.genesis
                    && &entry.governance == self.governance
                    && &entry.bridge == self.bridge
                    && &entry.shielded == self.shielded
                    && &entry.ledger == self.ledger
            });
        if cached.is_none() {
            validate_domain_sizes(self.governance, self.shielded, self.bridge)?;
        }
        let history = self
            .history
            .ok_or_else(|| io::Error::other("engine requires ordered history"))?;
        let wrapped = crate::keyed_ledger::runtime::preview(
            self.genesis,
            height,
            parent,
            self.ledger,
            cached.as_ref().map(|entry| (&entry.ledger, entry.wrapped)),
        )?;
        if let Some(entry) = cached.filter(|entry| entry.wrapped == wrapped) {
            return Ok(entry.root.clone());
        }
        let root = crate::state_commitment::ordered_history_state_root(
            self.genesis,
            self.governance,
            self.ledger,
            history,
            self.shielded,
            self.bridge,
            Some(&wrapped),
        )?;
        if proposal {
            let checked = CheckedEngineState {
                genesis: self.genesis.clone(),
                governance: self.governance.clone(),
                ledger: self.ledger.clone(),
                shielded: self.shielded.clone(),
                bridge: self.bridge.clone(),
                history: history.clone(),
                height,
                parent: parent.to_owned(),
                wrapped,
                root: root.clone(),
            };
            *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::new(checked));
        }
        Ok(root)
    }
}

pub(super) fn proposal_root<T>(plan: &BlockProposalPlan<'_, T>) -> io::Result<String> {
    let state = State {
        genesis: plan.genesis,
        governance: plan.governance,
        ledger: plan.ledger,
        shielded: plan.shielded,
        bridge: plan.bridge,
        batches: plan.ordered_batches,
        history: plan.ordered_history,
    };
    #[cfg(feature = "keyed-ledger")]
    if plan.genesis.ledger_engine_activation_height.is_some() {
        return state.engine_root(plan.block_height, &plan.parent_hash, true);
    }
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
    let state = State {
        genesis: plan.genesis,
        governance: plan.governance,
        ledger: plan.ledger,
        shielded: plan.shielded,
        bridge: plan.bridge,
        batches: ordered_batches,
        history: plan.ordered_history,
    };
    #[cfg(feature = "keyed-ledger")]
    if plan.genesis.ledger_engine_activation_height.is_some() {
        return state.engine_root(plan.block_height, &plan.parent_hash, false);
    }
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
    pub(crate) static STATE_FILE_LIMIT: std::cell::Cell<u64> =
        const { std::cell::Cell::new(postfiat_storage::MAX_STATE_FILE_BYTES) };
}

fn state_file_limit() -> u64 {
    #[cfg(test)]
    return STATE_FILE_LIMIT.with(std::cell::Cell::get);
    #[cfg(not(test))]
    postfiat_storage::MAX_STATE_FILE_BYTES
}

/// The state-file size of the finalized ledger, or `None` on the keyed
/// engine, which stores rows and has no whole-ledger bound.
///
/// On the legacy profile every block encodes the whole ledger, and
/// `proposal_root` refuses a post-state above the bound. A block that passes
/// it has no proposal root, and with the growth already queued every later
/// block fails the same way. Admission and proposal selection therefore
/// refuse that growth while empty, heartbeat and state-shrinking blocks can
/// still be built. This is local policy only: block validity and every root
/// are unchanged.
///
/// The size is counted once for each finalized tip, with no allocation.
/// Every admission and proposal on that tip reuses the result. The genesis
/// is read only for that one measurement when the caller has none.
pub(crate) fn finalized_state_file_bytes(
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
    if let Some(bytes) = cached {
        return Ok(bytes);
    }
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
    Ok(bytes)
}

/// The finalized size when it has entered the headroom below the bound,
/// where only work that does not grow the state is still taken.
pub(crate) fn exhausted_state_file_bytes(
    store: &NodeStore,
    genesis: Option<&Genesis>,
) -> io::Result<Option<u64>> {
    Ok(finalized_state_file_bytes(store, genesis)?.filter(|bytes| {
        postfiat_storage::state_growth_headroom_exhausted(*bytes, state_file_limit())
    }))
}

/// The admission refusal for one transaction while the headroom is spent.
///
/// `before` is the ledger the transaction executes on and `after` is its
/// dry-run result. Only a transaction that strictly grows the state is
/// refused. One that leaves the size unchanged or shrinks it is admitted,
/// because that is how the ledger gets its capacity back. The two sizes are
/// counted only inside the headroom. A measurement failure does not refuse:
/// proposal selection checks again.
pub(crate) fn admission_state_growth_refusal(
    store: &NodeStore,
    before: &LedgerState,
    after: &LedgerState,
) -> Option<(io::ErrorKind, &'static str, String)> {
    let finalized = exhausted_state_file_bytes(store, None).ok()??;
    let before = postfiat_storage::ledger_state_file_bytes(before).ok()?;
    let after = postfiat_storage::ledger_state_file_bytes(after).ok()?;
    (after > before).then(|| {
        (
            io::ErrorKind::InvalidInput,
            "state_size_limit",
            format!(
                "ledger state is {finalized} bytes, inside the growth headroom of the {} byte \
                 state limit; this transaction grows the state by {} bytes and is refused \
                 until the state shrinks",
                state_file_limit(),
                after - before
            ),
        )
    })
}

pub(crate) fn enforce_admission_state_growth(
    store: &NodeStore,
    before: &LedgerState,
    after: &LedgerState,
) -> io::Result<()> {
    match admission_state_growth_refusal(store, before, after) {
        Some((kind, code, message)) => Err(io::Error::new(
            kind,
            format!("mempool admission rejected `{code}`: {message}"),
        )),
        None => Ok(()),
    }
}

/// Why a selected batch may not be proposed, given the finalized size and the
/// state the batch leaves.
///
/// The post-state is measured for every batch on the legacy profile. Inside
/// the headroom a batch is refused when it grows the state at all. Outside
/// it a batch is refused when it alone takes the state past the bound, which
/// `proposal_root` would otherwise refuse after selection with no fallback.
pub(crate) fn batch_state_size_refusal(
    finalized: Option<u64>,
    post_state: &LedgerState,
) -> io::Result<Option<String>> {
    let Some(finalized) = finalized else {
        return Ok(None);
    };
    let limit = state_file_limit();
    let post = postfiat_storage::ledger_state_file_bytes(post_state)?;
    Ok(
        if postfiat_storage::state_growth_headroom_exhausted(finalized, limit) {
            (post > finalized).then(|| "ledger state is inside its growth headroom".to_string())
        } else {
            (post > limit).then(|| {
                format!("the selected batch grows the ledger state to {post} bytes, past the {limit} byte state limit")
            })
        },
    )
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

    /// A nested limit that restores the enclosing one.
    fn with_state_file_limit_inner<T>(limit: u64, run: impl FnOnce() -> T) -> T {
        let outer = STATE_FILE_LIMIT.with(|cell| cell.replace(limit));
        let result = run();
        STATE_FILE_LIMIT.with(|cell| cell.set(outer));
        result
    }

    fn batch(data_dir: &Path, name: &str) -> io::Result<TransactionBatch> {
        create_mempool_batch(MempoolBatchOptions {
            data_dir: data_dir.to_path_buf(),
            batch_file: data_dir.join(name),
            max_transactions: 8,
        })
    }

    fn pay(data_dir: &Path, to: &str, amount: u64) -> io::Result<MempoolEntry> {
        submit_transfer_to_mempool(TransferOptions {
            data_dir: data_dir.to_path_buf(),
            key_file: None,
            to: to.to_string(),
            amount,
        })
    }

    fn pay_new_account(data_dir: &Path) -> io::Result<MempoolEntry> {
        pay(
            data_dir,
            &create_dev_key_file().expect("key").address,
            1_000,
        )
    }

    fn node(chain_id: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let data_dir = dir.path().join("node");
        init(InitOptions {
            data_dir: data_dir.clone(),
            chain_id: chain_id.to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
        })
        .expect("init node");
        (dir, data_dir)
    }

    fn propose_and_apply(data_dir: &Path, name: &str) -> usize {
        let proposed = batch(data_dir, name).expect("proposal");
        let receipts = apply_batch(ApplyBatchOptions {
            data_dir: data_dir.to_path_buf(),
            batch_file: data_dir.join(name),
            certificate_file: None,
        })
        .expect("apply");
        assert!(receipts.iter().all(|receipt| receipt.accepted));
        assert_eq!(receipts.len(), proposed.transactions.len());
        receipts.len()
    }

    fn size(ledger: &LedgerState) -> u64 {
        postfiat_storage::ledger_state_file_bytes(ledger).expect("size")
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
        let empty =
            postfiat_storage::ledger_state_file_bytes(&store.read_ledger().expect("ledger"))
                .expect("size");
        assert_eq!(
            exhausted_state_file_bytes(&store, Some(&genesis)).unwrap(),
            None
        );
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

            // Admission refuses a transaction whose dry run grows the state.
            let error = pay_new_account(&data_dir).expect_err("admission near the cap");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains("growth headroom"), "{error}");
            assert!(error.to_string().contains("`state_size_limit`"), "{error}");

            // Proposal selection drops the queued growth instead of building
            // a block. `NotFound` is what the validator loop answers with a
            // heartbeat block, so the chain does not halt.
            let error = batch(&data_dir, "refused.batch.json").expect_err("growth near the cap");
            assert_eq!(error.kind(), io::ErrorKind::NotFound);
            assert!(error.to_string().contains("growth headroom"), "{error}");
            assert!(!data_dir.join("refused.batch.json").exists());
            let mempool = store.read_mempool().expect("mempool");
            assert!(mempool
                .pending
                .iter()
                .all(|entry| entry.tx_id != queued.tx_id));
            assert!(mempool.is_empty());

            // A batch that does not grow the state is still proposable, and
            // the state the guard protected still has a proposal root.
            let refusal = |finalized, state: &LedgerState| {
                batch_state_size_refusal(finalized, state).unwrap()
            };
            assert_eq!(refusal(Some(grown), &ledger), None);
            assert_eq!(refusal(Some(grown), &LedgerState::empty()), None);
            let mut larger = ledger.clone();
            larger.collected_private_fees.insert("fee".into(), 7);
            assert!(refusal(Some(grown), &larger)
                .unwrap()
                .contains("growth headroom"));
            assert_eq!(
                refusal(None, &larger),
                None,
                "the keyed engine has no such bound"
            );
            // The same three states decide admission.
            let admission = |after: &LedgerState| {
                admission_state_growth_refusal(&store, &ledger, after).map(|(_, code, _)| code)
            };
            assert_eq!(admission(&larger), Some("state_size_limit"));
            assert_eq!(
                admission(&ledger),
                None,
                "a neutral transaction is admitted"
            );
            assert_eq!(
                admission(&LedgerState::empty()),
                None,
                "so is a shrinking one"
            );
        });

        // The state the guard kept is unchanged and the chain is at the same tip.
        assert_eq!(store.read_ledger().expect("ledger"), ledger);
        // With the cap lifted the same node admits and proposes growth again.
        pay_new_account(&data_dir).expect("admission after the cap is lifted");
        batch(&data_dir, "again.batch.json").expect("proposal after the cap is lifted");
    }

    /// Near the cap a transaction that shrinks the state is admitted and
    /// proposed, while one that grows it is refused. Refusing every
    /// transaction there would lock out the ones that restore capacity.
    #[test]
    fn block_state_work_admits_a_shrinking_transaction_near_the_cap_and_refuses_a_growing_one() {
        let (_dir, data_dir) = node("postfiat-state-shrink-test");
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");
        let faucet = read_transfer_key_file(&data_dir, None)
            .expect("faucet key")
            .address;
        let balance =
            |ledger: &LedgerState, address: &str| ledger.account(address).expect("account").balance;

        // Far from the cap: an account holding half of the faucet's balance.
        let saver = create_dev_key_file().expect("key").address;
        let half = balance(&store.read_ledger().expect("ledger"), &faucet) / 2;
        pay(&data_dir, &saver, half).expect("admission far from the cap");
        assert_eq!(propose_and_apply(&data_dir, "fund.batch.json"), 1);
        let ledger = store.read_ledger().expect("ledger");
        let finalized = size(&ledger);
        let left = balance(&ledger, &faucet);
        assert!(
            left > 100_000_000,
            "the faucet balance has digits to lose: {left}"
        );

        with_state_file_limit(finalized + finalized / 16, || {
            assert_eq!(
                exhausted_state_file_bytes(&store, Some(&genesis)).unwrap(),
                Some(finalized),
                "the finalized state is inside the headroom"
            );

            // GROWING: a payment that creates an account is refused.
            let error = pay_new_account(&data_dir).expect_err("growth near the cap");
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
            assert!(error.to_string().contains("`state_size_limit`"), "{error}");
            assert!(error.to_string().contains("grows the state by"), "{error}");
            assert!(store.read_mempool().expect("mempool").is_empty());

            // SHRINKING: the faucet pays nearly all it has left to the
            // existing account. Its balance loses digits, the receiver's
            // gains at most one, and no entry is created.
            let shrinking = pay(&data_dir, &saver, left - 1_000_000)
                .expect("a shrinking transaction is admitted near the cap");
            let mempool = store.read_mempool().expect("mempool");
            assert!(mempool
                .pending
                .iter()
                .any(|entry| entry.tx_id == shrinking.tx_id));

            // Growth stays refused behind it, and the shrinking transaction
            // is proposed and applied under the same cap.
            pay_new_account(&data_dir).expect_err("growth near the cap");
            assert_eq!(propose_and_apply(&data_dir, "shrink.batch.json"), 1);
        });
        let after = store.read_ledger().expect("ledger");
        assert!(
            size(&after) < finalized,
            "the admitted transaction shrank the state: {} -> {}",
            finalized,
            size(&after)
        );
        assert!(balance(&after, &faucet) < 1_000_000);
    }

    /// A batch that takes the state from below the headroom past the cap is
    /// caught at selection and split, so a block is still proposed. Before,
    /// the candidate was measured only inside the headroom, and
    /// `proposal_root` refused this batch after selection with no fallback.
    #[test]
    fn block_state_work_splits_a_batch_that_jumps_from_below_the_headroom_past_the_cap() {
        let (_dir, data_dir) = node("postfiat-state-jump-test");
        let store = NodeStore::new(&data_dir);
        let genesis = store.read_genesis().expect("genesis");

        // Apply one warm-up payment so first-block fields are initialized, then
        // measure the exact marginal growth of one additional account creation.
        pay_new_account(&data_dir).expect("warmup admission");
        assert_eq!(propose_and_apply(&data_dir, "warmup.batch.json"), 1);
        let baseline = size(&store.read_ledger().expect("ledger"));
        pay_new_account(&data_dir).expect("admission");
        assert_eq!(propose_and_apply(&data_dir, "measure.batch.json"), 1);
        let finalized = size(&store.read_ledger().expect("ledger"));
        let growth = finalized - baseline;

        // Eight queued creations. The cap admits four of them and not eight,
        // and the finalized state is still below the headroom.
        let queued: Vec<String> = (0..8)
            .map(|_| pay_new_account(&data_dir).expect("admission").tx_id)
            .collect();
        let limit = finalized + 8 * growth - growth / 2;
        with_state_file_limit(limit, || {
            assert_eq!(
                exhausted_state_file_bytes(&store, Some(&genesis)).unwrap(),
                None,
                "the finalized state of {finalized} bytes is below the headroom of {limit}"
            );
            assert_eq!(
                finalized_state_file_bytes(&store, Some(&genesis)).unwrap(),
                Some(finalized)
            );

            // Selection takes a prefix that fits instead of all eight.
            let proposed = batch(&data_dir, "jump.batch.json").expect("a block is still proposed");
            assert_eq!(
                proposed.transactions.len(),
                4,
                "the batch was split in half"
            );
            // Nothing was dropped: the other half stays queued.
            let mempool = store.read_mempool().expect("mempool");
            assert_eq!(mempool.pending.len(), 4);
            for entry in &mempool.pending {
                assert!(queued.contains(&entry.tx_id));
            }
            let receipts = apply_batch(ApplyBatchOptions {
                data_dir: data_dir.clone(),
                batch_file: data_dir.join("jump.batch.json"),
                certificate_file: None,
            })
            .expect("the split batch has a proposal root and applies");
            assert_eq!(receipts.len(), 4);
            assert!(receipts.iter().all(|receipt| receipt.accepted));
            let applied = size(&store.read_ledger().expect("ledger"));
            assert!(applied > finalized && applied <= limit);

            // The decision itself, for a state outside the headroom: the
            // whole batch is refused only when it alone passes the cap. A
            // single transaction that does so is dropped by the caller.
            let post = store.read_ledger().expect("ledger");
            assert_eq!(
                batch_state_size_refusal(Some(finalized), &post).unwrap(),
                None
            );
            let refusal = with_state_file_limit_inner(applied - 1, || {
                batch_state_size_refusal(Some(baseline), &post).unwrap()
            });
            assert!(
                refusal.expect("refusal").contains("past the"),
                "one batch past the cap"
            );
        });
    }
}
