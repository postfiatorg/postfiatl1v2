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
#[serde(from = "StoredInputsV1")]
pub(super) struct Domains {
    pub governance: GovernanceState,
    pub shielded: ShieldedState,
    pub bridge: BridgeState,
    pub history: OrderedHistoryCommitment,
    pub registry: ValidatorRegistry,
}

/// The v1 encoding ends with a reserved empty array. Registry activation is
/// derived from governance and the registry on the certified parent.
#[derive(Serialize)]
struct EncodedInputsV1<'a> {
    #[serde(flatten)]
    state: &'a Domains,
    applied_updates: [(); 0],
}

#[derive(Deserialize)]
struct StoredInputsV1 {
    governance: GovernanceState,
    shielded: ShieldedState,
    bridge: BridgeState,
    history: OrderedHistoryCommitment,
    registry: ValidatorRegistry,
    #[serde(default, rename = "applied_updates")]
    _reserved: [(); 0],
}

impl From<StoredInputsV1> for Domains {
    fn from(inputs: StoredInputsV1) -> Self {
        Self {
            governance: inputs.governance,
            shielded: inputs.shielded,
            bridge: inputs.bridge,
            history: inputs.history,
            registry: inputs.registry,
        }
    }
}

impl Domains {
    fn encoding_v1(&self) -> EncodedInputsV1<'_> {
        EncodedInputsV1 {
            state: self,
            applied_updates: [],
        }
    }

    pub(super) fn serialize_v1<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        self.encoding_v1().serialize(serializer)
    }

    pub fn genesis(genesis: &Genesis, registry: ValidatorRegistry) -> io::Result<Self> {
        let governance = genesis.initial_governance();
        validate_validator_registry_for_validators(&registry, &active_validator_ids(&governance)?)?;
        Ok(Self {
            governance,
            shielded: pq_payment_fixture::genesis_shielded_state(genesis)?,
            bridge: BridgeState::empty(),
            history: OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &genesis_hash(genesis),
                genesis.protocol_version,
            )?,
            registry,
        })
    }

    /// Size of the canonical encoding, counted without allocating it.
    pub(super) fn encoded_bytes(&self) -> io::Result<usize> {
        struct Count(usize);
        impl io::Write for Count {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0 = self.0.saturating_add(bytes.len());
                Ok(bytes.len())
            }
            fn flush(&mut self) -> io::Result<()> {
                Ok(())
            }
        }
        let mut count = Count(0);
        serde_json::to_writer(&mut count, &self.encoding_v1())?;
        Ok(count.0)
    }

    pub(super) fn digest(&self) -> io::Result<Hash> {
        digest(&hash_hex(
            "postfiat.ledger_engine.replay_inputs.v1",
            &serde_json::to_vec(&self.encoding_v1())?,
        ))
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum DomainBinding {
    Digest(String),
    Legacy(Box<Domains>),
}

impl<'de> Deserialize<'de> for DomainBinding {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Binding;
        impl<'de> serde::de::Visitor<'de> for Binding {
            type Value = DomainBinding;

            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a domain digest or stored execution inputs")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(DomainBinding::Digest(value.to_owned()))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                let domains =
                    Domains::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
                Ok(DomainBinding::Legacy(Box::new(domains)))
            }
        }
        deserializer.deserialize_any(Binding)
    }
}

impl DomainBinding {
    fn matches(&self, domains: &Domains) -> io::Result<bool> {
        Ok(match self {
            Self::Digest(value) => digest(value)? == domains.digest()?,
            Self::Legacy(value) => value.as_ref() == domains,
        })
    }
}

#[derive(Serialize, Deserialize)]
pub(super) struct Evidence {
    parent: DomainBinding,
    post: DomainBinding,
    pub block: BlockRecord,
    pub archive: BatchArchiveEntry,
    wrapped: String,
}

#[cfg(test)]
thread_local! {
    static EXECUTED_HEIGHTS: std::cell::RefCell<Option<Vec<u64>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) fn trace_executions(f: impl FnOnce() -> io::Result<()>) -> io::Result<Vec<u64>> {
    EXECUTED_HEIGHTS.with(|slot| {
        *slot.borrow_mut() = Some(Vec::new());
        let result = f();
        let heights = slot.take().unwrap();
        result.map(|()| heights)
    })
}

pub(super) struct Execution {
    pub ledger: LedgerState,
    pub domains: Domains,
    pub receipts: Vec<Receipt>,
    pub changes: Changes,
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
    crate::policy_cutover::project(
        genesis,
        &mut post.governance,
        &mut ledger,
        height,
        &block.header.parent_hash,
    );
    if let Some(gate) =
        postfiat_types::navcoin_overlay_guardrails_v1_activation_height(genesis, &post.governance)
            .filter(|&g| g != 0 && view.height() >= g && !ledger.nav_assets.is_empty())
    {
        let cached = verifier.parent_root.lock().unwrap().clone();
        let root = match cached {
            Some((id, root)) if id == view.id() => root,
            // First child after a checkpoint. Use the engine-authenticated
            // component directly, without rebuilding the keyed ledger.
            _ => crate::state_commitment::ordered_history_state_root(
                genesis,
                &parent.governance,
                &ledger,
                &parent.history,
                &parent.shielded,
                &parent.bridge,
                Some(&view.wrapped()),
            )?,
        };
        postfiat_execution::checkpoint_nav_cutoff_with_governance(
            &mut ledger,
            parent.shielded.asset_orchard_balances(),
            view.height(),
            &root,
            gate,
            Some(&post.governance),
        );
    }
    let parent_numbered_count =
        crate::solana_exit_governance::numbered_parent_count(&post.governance);
    let due = replay::activate_committed_registry(
        genesis,
        &mut post.governance,
        height,
        post.registry.clone(),
    )?;
    if let Some(registry) = due.registry {
        post.registry = registry;
    }
    let (committee, registry) = if genesis.compact_votes_at(height) {
        consensus_artifacts::vote_registry_at(genesis, &post.governance, &post.registry, height)?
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
    replay::verify_archived_payload_with_state(
        genesis,
        block,
        archive,
        &post.governance,
        &post.shielded,
    )?;
    replay::validate_fastpay_pre_state_effects(&block.fastpay_pre_state_effects)?;
    replay::validate_fastpay_anchor_height(&ledger, &block.fastpay_pre_state_effects, height)?;
    for fence in &block.fastpay_pre_state_effects {
        if ledger.fastpay_fence(&fence.lock_id).is_some() {
            return Err(invalid("FastPay pre-state effect already anchored"));
        }
    }
    // A root-key chain settles its direct effects in the payload, at their phase.
    if genesis.root_account_hash.is_none() {
        replay::replay_confirmed_fastpay_fences_dependency_ordered(
            &mut ledger,
            &post.shielded,
            &block.fastpay_pre_state_effects,
            replay::FastPayFenceRules::at(genesis, &post.governance, block.header.height),
        )?;
    } else if !block.fastpay_pre_state_effects.iter().all(|fence| {
        fence.inputs.iter().all(|input| {
            ledger
                .owned_object(&input.id)
                .is_some_and(|object| object.version == input.version)
        })
    }) {
        return Err(invalid(
            "FastPay input must already exist in the certified parent",
        ));
    }
    let supply = native_pft_live_total(&ledger, &post.shielded)?;
    #[cfg(test)]
    let payload_start = std::time::Instant::now();
    let receipts = replay::execute_block_payload(
        genesis,
        block,
        archive,
        replay::RegistryReplayPolicy::PinnedOrdered(&[]),
        replay::ArchivedReplayState {
            parent_numbered_count,
            governance: &mut post.governance,
            ledger: &mut ledger,
            shielded: &mut post.shielded,
            bridge: &mut post.bridge,
            validator_registry: &post.registry,
        },
        false,
    )?;
    #[cfg(test)]
    EXECUTED_HEIGHTS.with(|slot| {
        if let Some(heights) = slot.borrow_mut().as_mut() {
            heights.push(height);
            eprintln!(
                "live and replay execution parity {height} {} ns",
                payload_start.elapsed().as_nanos()
            );
        }
    });
    // pending_attached checks uniqueness against both new and untouched rows.
    let changes = mirror.pending_attached(&ledger)?;
    verify_native_pft_transition(
        height,
        supply,
        native_pft_live_total(&ledger, &post.shielded)?,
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
    let route_root = ledger.block_pftl_receipt_root().map_err(invalid)?;
    if route_root != block.header.pftl_uniswap_receipt_root {
        return Err(invalid("engine PFTL receipt root differs"));
    }
    if let Some(registry) = replay::registry_after_due_updates(
        genesis,
        &post.governance,
        height,
        parent.registry.clone(),
    )? {
        post.registry = registry;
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
        parent: &Domains,
        block: BlockRecord,
        archive: BatchArchiveEntry,
        post: &Domains,
        wrapped: Hash,
    ) -> io::Result<Self> {
        Ok(Self {
            parent: DomainBinding::Digest(bytes_to_hex(&parent.digest()?)),
            block,
            archive,
            post: DomainBinding::Digest(bytes_to_hex(&post.digest()?)),
            wrapped: bytes_to_hex(&wrapped),
        })
    }
    pub fn check_parent(&self, parent: &Domains) -> io::Result<()> {
        if !self.parent.matches(parent)? {
            return Err(invalid("checkpoint parent domains mismatch"));
        }
        Ok(())
    }
    pub fn checked_block(
        &self,
        genesis: &Genesis,
        view: &View,
        execution: &Execution,
    ) -> io::Result<Block> {
        if !self.post.matches(&execution.domains)? {
            return Err(invalid(
                "engine evidence non-ledger domains differ from replay",
            ));
        }
        let wrapped = digest(&self.wrapped)?;
        let root = crate::state_commitment::ordered_history_state_root(
            genesis,
            &execution.domains.governance,
            &execution.ledger,
            &execution.domains.history,
            &execution.domains.shielded,
            &execution.domains.bridge,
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
    /// Hash of `genesis`, computed once when the verifier is bound to it.
    pub genesis_hash: String,
    replay_parent: Mutex<Option<ReplayParent>>,
    checkpoint_parent: Mutex<Option<ReplayParent>>,
    parents: Mutex<BTreeMap<Hash, u64>>,
    clock: Mutex<Vec<BlockRecord>>,
    parent_root: Mutex<Option<(Hash, String)>>,
    origin: (Hash, Domains),
    base: Mutex<Option<(Hash, Domains)>>,
    cursor: Mutex<Option<(Hash, Domains)>>,
    prepared: Mutex<Option<(Hash, Hash, Block, Domains)>>,
}
#[derive(Clone)]
pub(super) struct ReplayParent {
    id: Hash,
    wrapped: Hash,
    ledger: LedgerState,
    mirror: Mirror,
}

impl ReplayParent {
    pub(super) fn snapshot(view: &View, ledger: &LedgerState, mirror: &Mirror) -> Self {
        Self {
            id: view.id(),
            wrapped: view.wrapped(),
            ledger: ledger.clone(),
            mirror: mirror.clone(),
        }
    }
}

impl Verifier {
    pub fn new(genesis: Genesis, id: Hash, initial: Domains) -> io::Result<Self> {
        Ok(Self {
            genesis_hash: genesis_hash(&genesis),
            genesis,
            replay_parent: Mutex::new(None),
            checkpoint_parent: Mutex::new(None),
            parents: Mutex::new(BTreeMap::from([(id, 0)])),
            parent_root: Mutex::new(None),
            clock: Mutex::new(Vec::new()),
            origin: (id, initial),
            base: Mutex::new(None),
            cursor: Mutex::new(None),
            prepared: Mutex::new(None),
        })
    }
    pub fn for_checkpoint(&self) -> Self {
        Self {
            genesis: self.genesis.clone(),
            genesis_hash: self.genesis_hash.clone(),
            origin: self.origin.clone(),
            parents: Mutex::new(self.parents.lock().unwrap().clone()),
            base: Mutex::new(self.base.lock().unwrap().clone()),
            cursor: Mutex::new(None),
            parent_root: Mutex::new(None),
            clock: Mutex::new(self.clock()),
            prepared: Mutex::new(None),
            replay_parent: Mutex::new(self.checkpoint_parent.lock().unwrap().clone()),
            checkpoint_parent: Mutex::new(None),
        }
    }

    pub fn remember_parent(&self, id: Hash, wrapped: Hash, ledger: LedgerState, mirror: Mirror) {
        *self.replay_parent.lock().unwrap() = Some(ReplayParent {
            id,
            wrapped,
            ledger,
            mirror,
        });
    }

    // The engine independently checks the staged root *after* its callback.
    // A cached execution becomes usable only when a published view confirms
    // both its certified block ID and its wrapped root.
    pub fn take_parent(&self, view: &View) -> io::Result<(LedgerState, Mirror)> {
        let (ledger, mirror) = if let Some(parent) = self
            .replay_parent
            .lock()
            .unwrap()
            .take()
            .filter(|parent| parent.id == view.id() && parent.wrapped == view.wrapped())
        {
            (parent.ledger, parent.mirror)
        } else {
            super::restore_ledger(view)?
        };
        self.remember_installed_parent(view, &ledger, &mirror);
        Ok((ledger, mirror))
    }

    pub(super) fn remember_installed_parent(
        &self,
        view: &View,
        ledger: &LedgerState,
        mirror: &Mirror,
    ) {
        let installed = self
            .base
            .lock()
            .unwrap()
            .as_ref()
            .map_or(self.origin.0, |(id, _)| *id);
        if view.id() == installed {
            self.checkpoint_parent
                .lock()
                .unwrap()
                .get_or_insert_with(|| ReplayParent::snapshot(view, ledger, mirror));
        }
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
        // The restart clock consults headers. Keep the FastPay witness in the
        // certified evidence, outside this separately persisted clock window.
        recent.push(BlockRecord {
            header: block.header.clone(),
            receipt_ids: block.receipt_ids.clone(),
            fastpay_pre_state_effects: Vec::new(),
        });
        Ok(())
    }

    pub fn clock(&self) -> Vec<BlockRecord> {
        self.clock.lock().unwrap().clone()
    }

    pub fn restore_clock(&self, mut clock: Vec<BlockRecord>) {
        for block in &mut clock {
            block.fastpay_pre_state_effects.clear();
        }
        *self.clock.lock().unwrap() = clock;
    }

    pub fn domains(&self, id: Hash) -> io::Result<Domains> {
        if self.origin.0 == id {
            return Ok(self.origin.1.clone());
        }
        for slot in [&self.cursor, &self.base] {
            if let Some((_, value)) = slot.lock().unwrap().as_ref().filter(|(key, _)| *key == id) {
                return Ok(value.clone());
            }
        }
        Err(invalid("missing authenticated checkpoint parent"))
    }

    pub fn set_base(
        &self,
        id: Hash,
        domains: Domains,
        parent: Option<ReplayParent>,
    ) -> io::Result<()> {
        let mut parents = self.parents.lock().unwrap();
        parents.retain(|_, height| *height > domains.history.count);
        parents.insert(id, domains.history.count);
        self.replay_parent.lock().unwrap().take();
        *self.checkpoint_parent.lock().unwrap() = parent;
        *self.base.lock().unwrap() = Some((id, domains));
        Ok(())
    }

    /// Bytes of the state a journal replay has rebuilt so far: the parent it
    /// keeps for the next block and that block's domains. `None` when the
    /// last verified block was not replayed here.
    pub fn replayed_host_state_bytes(&self) -> io::Result<Option<usize>> {
        let parent = self.replay_parent.lock().unwrap();
        let cursor = self.cursor.lock().unwrap();
        match (parent.as_ref(), cursor.as_ref()) {
            (Some(parent), Some((id, domains))) if parent.id == *id => Ok(Some(
                super::runtime::host_state_bytes(&parent.mirror, domains)?,
            )),
            _ => Ok(None),
        }
    }

    pub fn prepare(
        &self,
        view: &View,
        bytes: &[u8],
        checked: Block,
        post: Domains,
    ) -> io::Result<()> {
        *self.prepared.lock().unwrap() = Some((
            view.id(),
            digest(&hash_hex("postfiat.ledger_engine.evidence.v1", bytes))?,
            checked,
            post,
        ));
        Ok(())
    }
    pub fn verify(&self, view: &View, bytes: &[u8]) -> io::Result<Block> {
        // Replaying a block asks for the genesis hash many times; hash the
        // genesis once per block here instead of at each of those calls.
        postfiat_execution::with_genesis_hash_memo(&self.genesis, || {
            self.verify_with_genesis_hash(view, bytes)
        })
    }
    fn verify_with_genesis_hash(&self, view: &View, bytes: &[u8]) -> io::Result<Block> {
        let evidence: Evidence = serde_json::from_slice(bytes)?;
        let parent = self.domains(view.id())?;
        evidence.check_parent(&parent)?;
        let pending = self.prepared.lock().unwrap();
        let (block, post) = if let Some((_, _, block, post)) =
            pending.as_ref().filter(|(id, hash, _, _)| {
                *id == view.id()
                    && bytes_to_hex(hash) == hash_hex("postfiat.ledger_engine.evidence.v1", bytes)
            }) {
            (block.clone(), post.clone())
        } else {
            drop(pending);
            let (ledger, mut mirror) = self.take_parent(view)?;
            let mut execution = execute(
                self,
                view,
                &parent,
                ledger,
                &mirror,
                &evidence.block,
                &evidence.archive,
            )?;
            let checked = evidence.checked_block(&self.genesis, view, &execution)?;
            mirror.advance(&mut execution.ledger)?;
            self.remember_parent(
                checked.id,
                digest(&evidence.wrapped)?,
                execution.ledger,
                mirror,
            );
            (checked, execution.domains)
        };
        *self.parent_root.lock().unwrap() = Some((block.id, evidence.block.header.state_root));
        self.parents.lock().unwrap().insert(block.id, block.height);
        *self.cursor.lock().unwrap() = Some((block.id, post));
        Ok(block)
    }
}
