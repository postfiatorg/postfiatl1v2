//! Interpreter for certified ledger evidence. Reopen starts from the configured
//! public genesis committee. Each authenticated parent fixes the non-ledger
//! execution inputs and the committee allowed to certify its successor.
use crate::*;
use postfiat_state_engine::{Block, Hash, View};
use postfiat_storage::OrderedHistoryCommitment;
use postfiat_types::keyed_ledger::{Changes, Mirror};
use std::sync::Mutex;

pub(super) fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}

pub(super) fn digest(s: &str) -> io::Result<Hash> {
    hex_to_bytes(s)
        .map_err(invalid_data)?
        .try_into()
        .map_err(|_| invalid("expected SHA3-384 digest"))
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Domains {
    pub governance: GovernanceState,
    pub shielded: ShieldedState,
    pub bridge: BridgeState,
    pub history: OrderedHistoryCommitment,
    pub registry: ValidatorRegistry,
    applied_updates: BTreeSet<String>,
}

impl Domains {
    pub fn genesis(genesis: &Genesis, registry: ValidatorRegistry) -> io::Result<Self> {
        validate_validator_registry_for_count(&registry, genesis.validator_count)?;
        Ok(Self {
            governance: GovernanceState::new(genesis.validator_count),
            shielded: pq_payment_fixture::genesis_shielded_state(genesis)?,
            bridge: BridgeState::empty(),
            history: OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
            )?,
            registry,
            applied_updates: BTreeSet::new(),
        })
    }

    fn digest(&self) -> io::Result<Hash> {
        digest(&hash_hex(
            "postfiat.ledger_engine.replay_inputs.v1",
            &serde_json::to_vec(self)?,
        ))
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Evidence {
    pub parent: Domains,
    pub post: Domains,
    pub block: BlockRecord,
    pub archive: BatchArchiveEntry,
    wrapped: String,
}

pub(super) struct Execution {
    pub ledger: LedgerState,
    pub domains: Domains,
    pub receipts: Vec<Receipt>,
    pub changes: Changes,
}

// The held account balances cancel between the two sides of a block. Check the
// rest of the custody lanes with the existing exhaustive supply implementation.
fn non_account_supply(ledger: &LedgerState, shielded: &ShieldedState) -> io::Result<u128> {
    let mut custody = ledger.clone();
    custody.accounts = Default::default();
    native_pft_live_total(&custody, shielded)
}

pub(super) fn execute(
    verifier: &Verifier,
    view: &View,
    parent: &Domains,
    mut ledger: LedgerState,
    mirror: &Mirror,
    block: &BlockRecord,
    archive: &BatchArchiveEntry,
) -> io::Result<Execution> {
    use crate::block_replay_wallet as replay;
    let genesis = &verifier.genesis;
    let height = block.header.height;
    if Some(height) != view.height().checked_add(1)
        || parent.history.count != view.height()
        || (height == 1 && block.header.parent_hash != "genesis")
        || (height > 1 && digest(&block.header.parent_hash)? != view.id())
    {
        return Err(invalid(
            "engine block does not extend the authenticated parent",
        ));
    }
    let mut post = parent.clone();
    let parent_numbered_count =
        crate::solana_exit_governance::numbered_parent_count(&post.governance);
    let policy = replay::RegistryReplayPolicy::PinnedOrdered(&[]);
    let mut applied = post.applied_updates.into_iter().collect();
    replay::activate_validator_registry_updates_for_height(
        genesis,
        &mut post.registry,
        &mut post.governance,
        &mut applied,
        block,
        policy,
    )?;
    post.applied_updates = applied.into_iter().collect();
    let (committee, registry) = if genesis.compact_votes_at(height) {
        consensus_artifacts::vote_registry_at(&post.governance, &post.registry, height)?
    } else {
        (
            active_validator_ids(&post.governance)?,
            post.registry.clone(),
        )
    };
    verify_block_certificate_evidence(genesis, block, &registry, &committee)?;
    let payload_hash = batch_archive_payload_hash(
        genesis,
        &archive.batch_kind,
        &archive.batch_id,
        &archive.payload_json,
    )?;
    if payload_hash != archive.payload_hash {
        return Err(invalid("engine payload digest mismatch"));
    }
    replay::verify_replayed_block_identity(
        genesis,
        block,
        &payload_hash,
        &post.governance,
        &registry,
        &committee,
    )?;
    verifier.check_clock(block, &post, &committee, &registry)?;
    replay::verify_archived_payload(genesis, block, archive)?;
    replay::validate_fastpay_pre_state_effects(&block.fastpay_pre_state_effects)?;
    for fence in &block.fastpay_pre_state_effects {
        if ledger
            .fastpay_version_fences
            .iter()
            .any(|prior| prior.lock_id == fence.lock_id)
        {
            return Err(invalid("FastPay pre-state effect already anchored"));
        }
    }
    replay::replay_confirmed_fastpay_fences_dependency_ordered(
        &mut ledger,
        &post.shielded,
        &block.fastpay_pre_state_effects,
        post.governance.fastpay_fee_v1_activation_height(),
    )?;
    let before_changes = mirror.pending_attached(&ledger)?;
    let supply = non_account_supply(&ledger, &post.shielded)?;
    let receipts = replay::replay_archived_payload(
        genesis,
        block,
        archive,
        policy,
        replay::ArchivedReplayState {
            parent_numbered_count,
            governance: &mut post.governance,
            ledger: &mut ledger,
            shielded: &mut post.shielded,
            bridge: &mut post.bridge,
            validator_registry: &post.registry,
        },
    )?;
    // pending_attached checks uniqueness against both new and untouched rows.
    let changes = mirror.pending_attached(&ledger)?;
    let (before_accounts, after_accounts) =
        mirror.changed_account_totals(&before_changes, &changes)?;
    verify_native_pft_transition(
        height,
        supply
            .checked_add(before_accounts)
            .ok_or_else(|| invalid("native supply overflow"))?,
        non_account_supply(&ledger, &post.shielded)?
            .checked_add(after_accounts)
            .ok_or_else(|| invalid("native supply overflow"))?,
        &receipts,
    )?;
    if !receipts.iter().map(|r| &r.tx_id).eq(&block.receipt_ids)
        || bridge_exit_root_for_block(genesis, &post.governance, &ledger, &receipts, height)?
            != block.header.bridge_exit_root
        || external_lane_export_root_for_block(
            genesis,
            &post.governance,
            &ledger,
            &receipts,
            height,
        )? != block.header.external_lane_export_root
    {
        return Err(invalid("engine receipts or export commitments differ"));
    }
    let route_root = ledger
        .pftl_uniswap_routes
        .iter()
        .any(|r| r.v2.is_some())
        .then(|| postfiat_types::pftl_uniswap_consensus_receipt_root(&ledger.pftl_uniswap_receipts))
        .transpose()
        .map_err(invalid)?;
    if route_root != block.header.pftl_uniswap_receipt_root {
        return Err(invalid("engine PFTL receipt root differs"));
    }
    post.history = post.history.append(&block.header.batch_id)?;
    Ok(Execution {
        ledger,
        domains: post,
        receipts,
        changes,
    })
}

impl Evidence {
    pub fn new(
        parent: Domains,
        block: BlockRecord,
        archive: BatchArchiveEntry,
        post: Domains,
        wrapped: Hash,
    ) -> Self {
        Self {
            parent,
            block,
            archive,
            post,
            wrapped: bytes_to_hex(&wrapped),
        }
    }
    pub fn checked_block(
        &self,
        genesis: &Genesis,
        view: &View,
        execution: &Execution,
    ) -> io::Result<Block> {
        if execution.domains != self.post {
            return Err(invalid(
                "engine evidence non-ledger domains differ from replay",
            ));
        }
        let wrapped = digest(&self.wrapped)?;
        let root = crate::state_commitment::ordered_history_state_root(
            genesis,
            &self.post.governance,
            &execution.ledger,
            &self.post.history,
            &self.post.shielded,
            &self.post.bridge,
            Some(&wrapped),
        )?;
        if root != self.block.header.state_root {
            return Err(invalid(
                "engine preview differs from certified v3 state root",
            ));
        }
        Ok(Block {
            height: self.block.header.height,
            parent: view.id(),
            id: digest(&self.block.header.block_hash)?,
            version: genesis.protocol_version,
            prior: view.checkpoint(),
            due: true,
            signed_root: Some(wrapped),
            receipts: execution
                .receipts
                .iter()
                .map(serde_json::to_vec)
                .collect::<Result<_, _>>()?,
            changes: super::engine_changes(execution.changes.clone()),
        })
    }
}

// The table contains digests of states derived by certificate verification and
// execution in this process. It is rebuilt from genesis, including on import.
pub(super) struct Verifier {
    pub genesis: Genesis,
    parents: Mutex<BTreeMap<Hash, Hash>>,
    clock: Mutex<Vec<BlockRecord>>,
    prepared: Mutex<Option<(Hash, Hash, Block)>>,
}
impl Verifier {
    pub fn new(genesis: Genesis, id: Hash, initial: Domains) -> io::Result<Self> {
        Ok(Self {
            genesis,
            parents: Mutex::new(BTreeMap::from([(id, initial.digest()?)])),
            clock: Mutex::new(Vec::new()),
            prepared: Mutex::new(None),
        })
    }
    fn check_clock(
        &self,
        block: &BlockRecord,
        parent: &Domains,
        committee: &[String],
        registry: &ValidatorRegistry,
    ) -> io::Result<()> {
        let height = block.header.height;
        crate::block_clock::validate_block_clock_presence(
            &self.genesis,
            height,
            block.header.block_time_ms,
            &block.header.late_votes,
        )?;
        if self.genesis.block_clock_activation_height.is_none() {
            return Ok(());
        }
        // Compaction can revisit an earlier, already authenticated block. Its
        // ID binds the clock fields and the parent. Certificates may vary.
        if self
            .parents
            .lock()
            .unwrap()
            .contains_key(&digest(&block.header.block_hash)?)
        {
            return Ok(());
        }
        let mut recent = self.clock.lock().unwrap();
        if height > 1
            && !recent.iter().any(|r| {
                r.header.height == height - 1 && r.header.block_hash == block.header.parent_hash
            })
        {
            return Err(invalid("missing authenticated block clock parent"));
        }
        recent.retain(|r| {
            r.header.height < height
                && r.header.height
                    >= height.saturating_sub(postfiat_types::LATE_VOTE_MAX_SPAN_BLOCKS)
        });
        let mut committees =
            crate::block_clock::Committees::new(&parent.governance, &parent.registry);
        committees.record(height, committee, registry);
        crate::block_clock::validate_replayed_block_clock(
            &self.genesis,
            &mut committees,
            block,
            &recent,
            0,
        )?;
        recent.push(block.clone());
        Ok(())
    }

    pub fn prepare(&self, view: &View, bytes: &[u8], checked: Block) -> io::Result<()> {
        *self.prepared.lock().unwrap() = Some((
            view.id(),
            digest(&hash_hex("postfiat.ledger_engine.evidence.v1", bytes))?,
            checked,
        ));
        Ok(())
    }
    pub fn verify(&self, view: &View, bytes: &[u8]) -> io::Result<Block> {
        let evidence: Evidence = serde_json::from_slice(bytes)?;
        if self.parents.lock().unwrap().get(&view.id()) != Some(&evidence.parent.digest()?) {
            return Err(invalid(
                "engine evidence has unauthenticated parent domains",
            ));
        }
        let pending = self.prepared.lock().unwrap().take();
        let block = if let Some((_, _, block)) = pending.filter(|(id, hash, _)| {
            *id == view.id()
                && bytes_to_hex(hash) == hash_hex("postfiat.ledger_engine.evidence.v1", bytes)
        }) {
            block
        } else {
            let (ledger, mirror) = super::restore_ledger(view)?;
            let execution = execute(
                self,
                view,
                &evidence.parent,
                ledger,
                &mirror,
                &evidence.block,
                &evidence.archive,
            )?;
            evidence.checked_block(&self.genesis, view, &execution)?
        };
        self.parents
            .lock()
            .unwrap()
            .insert(block.id, evidence.post.digest()?);
        Ok(block)
    }
}
