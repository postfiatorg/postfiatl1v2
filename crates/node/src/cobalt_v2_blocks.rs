//! Single-writer Cobalt v2 block adapter. Consensus supplies final blocks.
//! The final block and its tip are durable before the slots snapshot can
//! skip CHECKs or prune proofs. Reopening repairs interrupted commits.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use postfiat_consensus_cobalt::v2::{
    blocks::{
        may_vote, AppliedBlockEffects, BlockReplayState, BlockVoteRefusal, CobaltBlock,
        ProgramCapabilities, ProposeOutcome, ReproposalCache, StartBlock, VoteOutcome,
    },
    slots::IncompleteMarkStatus,
    wire::{
        CheckCoinKey, CobaltBlockFields, Error, ListedAmendment, TrustView, Value,
        MAX_MESSAGE_BYTES,
    },
};
use postfiat_crypto_provider::{sha3_256_bytes, SignatureKeyPair};
use serde::{Deserialize, Serialize};

use crate::cobalt_v2_runtime::{CobaltV2Node, NodeConfig, Status};

/// The initial ledger state is independent of which changes this binary supports.
#[derive(Clone)]
pub struct BlockNodeConfig {
    pub start: StartBlock,
    pub initial_rules: BTreeMap<String, bool>,
    pub initial_settings: BTreeMap<String, u64>,
    pub capabilities: ProgramCapabilities,
}

fn invalid(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

fn listed_value(entry: &ListedAmendment) -> io::Result<(u64, Value)> {
    let value = Value {
        amendment_digest: entry.amendment.digest().map_err(invalid)?,
        time: entry.time_ms,
    };
    Ok((entry.amendment.slot, value))
}

const BLOCKS: &str = "cobalt-v2.blocks";
const STAGING: &str = "cobalt-v2.blocks.staging";
const START: &str = "start";
const TIP: &str = "tip";
const FINALIZING: &str = "finalizing";
const PENDING: &str = "pending";
const TEMP: &str = "write.tmp";

/// Local finality record. The chained hash covers the start anchor and
/// every committed block up to `height`.
fn tip_bytes(height: u64, x_ms: u64, z_ms: u64, hash: [u8; 32]) -> Vec<u8> {
    let mut bytes = height.to_be_bytes().to_vec();
    bytes.extend(x_ms.to_be_bytes());
    bytes.extend(z_ms.to_be_bytes());
    bytes.extend(hash);
    bytes.extend(sha3_256_bytes(&bytes));
    bytes
}

fn chain_tip(previous: [u8; 32], block_hash: [u8; 32]) -> [u8; 32] {
    let mut bytes = [0u8; 64];
    bytes[..32].copy_from_slice(&previous);
    bytes[32..].copy_from_slice(&block_hash);
    sha3_256_bytes(&bytes)
}

fn read_bounded(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take(max_bytes as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > max_bytes {
        return Err(invalid(Error::Length));
    }
    Ok(bytes)
}

/// One checksummed file per final height, under the runtime's exclusive
/// directory lock. Local framing is height, X, then Appendix A block fields.
pub struct CobaltV2BlockStore {
    root: PathBuf,
    tip_hash: [u8; 32],
}

impl CobaltV2BlockStore {
    // Only under a fresh runtime reservation. Never remove final blocks,
    // pending work, unexpected files, symlinks or a non-genesis tip.
    fn discard_preparation(path: &Path) -> io::Result<()> {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Ok(m) if m.is_dir() => {}
            Err(e) => return Err(e),
            _ => return Err(invalid(Error::InconsistentLog)),
        }
        let mut files = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if !entry.file_type()?.is_file()
                || !matches!(entry.file_name().to_str(), Some(START | TIP | TEMP))
            {
                return Err(invalid(Error::InconsistentLog));
            }
            if path.ends_with(BLOCKS) && entry.file_name() == TIP {
                let tip = read_bounded(&entry.path(), 88)?;
                if tip.len() != 88 || tip[..8] != [0; 8] || tip[56..] != sha3_256_bytes(&tip[..56])
                {
                    return Err(invalid(Error::InconsistentLog));
                }
            }
            files.push(entry.path());
        }
        for file in files {
            fs::remove_file(file)?;
        }
        fs::remove_dir(path)
    }

    fn prepare(dir: &Path, anchor: [u8; 32], state: &BlockReplayState) -> io::Result<()> {
        let staged = Self {
            root: dir.join(STAGING),
            tip_hash: anchor,
        };
        let root = dir.join(BLOCKS);
        Self::discard_preparation(&staged.root)?;
        Self::discard_preparation(&root)?;
        fs::create_dir(&staged.root)?;
        // Each write syncs the file and, after rename, the staging directory.
        staged.write(START, &anchor)?;
        staged.write(TIP, &tip_bytes(0, state.last_x_ms, state.last_z_ms, anchor))?;
        fs::rename(staged.root, &root)?;
        File::open(&root)?.sync_all()?;
        File::open(dir)?.sync_all()
    }

    fn open(dir: &Path, anchor: [u8; 32]) -> io::Result<Self> {
        let store = Self {
            root: dir.join(BLOCKS),
            tip_hash: anchor,
        };
        // Never bootstrap a missing block store or tip from a slots snapshot.
        if read_bounded(&store.root.join(START), anchor.len())? != anchor {
            return Err(invalid(Error::InvalidGenesis));
        }
        match fs::remove_file(store.root.join(TEMP)) {
            Ok(()) => File::open(&store.root)?.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        Ok(store)
    }

    fn clear_pending(&self) -> io::Result<()> {
        match fs::remove_file(self.root.join(PENDING)) {
            Ok(()) => File::open(&self.root)?.sync_all(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn write(&self, name: &str, data: &[u8]) -> io::Result<()> {
        let temp = self.root.join(TEMP);
        let result = (|| {
            let mut file = File::create_new(&temp)?;
            file.write_all(data)?;
            file.sync_all()?;
            drop(file);
            fs::rename(&temp, self.root.join(name))
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(&temp);
            return Err(e);
        }
        File::open(&self.root)?.sync_all()
    }

    fn save(&self, name: &str, block: &CobaltBlock) -> io::Result<[u8; 32]> {
        let mut bytes = block.height.to_be_bytes().to_vec();
        bytes.extend(block.x_ms.to_be_bytes());
        bytes.extend(block.fields.encode().map_err(invalid)?);
        let hash = sha3_256_bytes(&bytes);
        bytes.extend(hash);
        self.write(name, &bytes)?;
        Ok(hash)
    }

    fn read(&self, name: &str, check: CheckCoinKey<'_>) -> io::Result<(CobaltBlock, [u8; 32])> {
        let path = self.root.join(name);
        // Bound the local read directly without a metadata TOCTOU window.
        let bytes = read_bounded(&path, 48 + MAX_MESSAGE_BYTES)?;
        if bytes.len() < 16 + 32 {
            return Err(invalid(Error::Length));
        }
        let (data, checksum) = bytes.split_at(bytes.len() - 32);
        let hash = sha3_256_bytes(data);
        if hash != checksum {
            return Err(invalid(Error::InconsistentLog));
        }
        let block = CobaltBlock {
            height: u64::from_be_bytes(data[..8].try_into().unwrap()),
            x_ms: u64::from_be_bytes(data[8..16].try_into().unwrap()),
            fields: CobaltBlockFields::decode(&data[16..], check).map_err(invalid)?,
        };
        Ok((block, hash))
    }

    fn commit_final_block(&mut self, block: &CobaltBlock) -> io::Result<()> {
        // Only a final decision can create FINALIZING. Unlike TEMP and
        // PENDING, this checksummed record is durable and must be replayed.
        let block_hash = self.save(FINALIZING, block)?;
        let tip_hash = chain_tip(self.tip_hash, block_hash);
        self.publish_final(block, tip_hash)?;
        self.tip_hash = tip_hash;
        Ok(())
    }

    fn publish_final(&self, block: &CobaltBlock, tip_hash: [u8; 32]) -> io::Result<()> {
        self.write(
            TIP,
            &tip_bytes(block.height, block.x_ms, block.fields.z_ms, tip_hash),
        )?;
        fs::rename(
            self.root.join(FINALIZING),
            self.root.join(format!("{:020}.block", block.height)),
        )?;
        File::open(&self.root)?.sync_all()
    }

    /// Validate and replay all durable blocks without mutating disk yet.
    /// Returns any staged `FINALIZING` block that still needs publication.
    fn verify_replay(
        &mut self,
        state: &mut BlockReplayState,
        anchor: [u8; 32],
        check: CheckCoinKey<'_>,
    ) -> io::Result<Option<(CobaltBlock, [u8; 32])>> {
        let durable = read_bounded(&self.root.join(TIP), 88)?;
        let mut names = Vec::new();
        for file in fs::read_dir(&self.root)? {
            let name = file?
                .file_name()
                .into_string()
                .map_err(|_| invalid(Error::InconsistentLog))?;
            if !matches!(name.as_str(), START | TIP | FINALIZING | PENDING) {
                names.push(name);
            }
        }
        names.sort_unstable();
        let mut hash = anchor;
        for name in names {
            let (block, digest) = self.read(&name, check)?;
            if name != format!("{:020}.block", block.height) {
                return Err(invalid(Error::InconsistentLog));
            }
            // Replay requires consecutive heights beginning at one.
            state.apply_block(&block).map_err(invalid)?;
            hash = chain_tip(hash, digest);
        }
        // Compare the entire record, including the checksum. A crash during
        // publication can leave only the old tip or the staged block's tip.
        let matches_history =
            durable == tip_bytes(state.last_height, state.last_x_ms, state.last_z_ms, hash);
        if self.root.join(FINALIZING).try_exists()? {
            let (block, digest) = self.read(FINALIZING, check)?;
            state.apply_block(&block).map_err(invalid)?;
            let next_hash = chain_tip(hash, digest);
            if !matches_history
                && durable
                    != tip_bytes(
                        state.last_height,
                        state.last_x_ms,
                        state.last_z_ms,
                        next_hash,
                    )
            {
                return Err(invalid(Error::InconsistentLog));
            }
            self.tip_hash = next_hash;
            Ok(Some((block, next_hash)))
        } else if !matches_history {
            Err(invalid(Error::InconsistentLog))
        } else {
            self.tip_hash = hash;
            Ok(None)
        }
    }
}

/// Local operator diagnostics. None of these estimates drives agreement.
#[derive(Debug, Serialize, Deserialize)]
pub struct BlockStatus {
    /// Runtime snapshot with completeness queried through the latest multiple
    /// of 15 seconds at or before X - W.
    pub runtime: Status,
    /// Z + W + D - X for the latest complete Z a fresh proposal can name.
    /// Zero is the last admissible millisecond. Negative means blocks wait.
    pub remaining_block_time_ms: i128,
    /// First gap even if it is later than X - W.
    pub first_incomplete: Option<IncompleteMarkStatus>,
    /// Local X minus the median latest CHECK time of trusted peers. Negative
    /// means behind. Subject to delivery lag and 15-second granularity.
    /// Unknown for X = 0 or without samples from a majority of distinct
    /// trusted peers. Marks over two minutes behind X are stale.
    pub clock_offset_ms: Option<i64>,
}

pub struct CobaltV2BlockNode<'a> {
    node: CobaltV2Node<'a>,
    state: BlockReplayState,
    capabilities: ProgramCapabilities,
    cache: ReproposalCache,
    store: CobaltV2BlockStore,
    check: CheckCoinKey<'a>,
    halted: bool,
}

impl<'a> CobaltV2BlockNode<'a> {
    /// Reserve a fresh validator directory. Never infer a new identity
    /// from a missing snapshot.
    pub fn create_new(
        dir: impl AsRef<Path>,
        config: NodeConfig,
        blocks: BlockNodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
    ) -> io::Result<Self> {
        Self::start(dir.as_ref(), config, blocks, signer, check, true)
    }

    /// Replay final blocks against the original validator snapshot.
    pub fn open_existing(
        dir: impl AsRef<Path>,
        config: NodeConfig,
        blocks: BlockNodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
    ) -> io::Result<Self> {
        Self::start(dir.as_ref(), config, blocks, signer, check, false)
    }

    fn start(
        dir: &Path,
        config: NodeConfig,
        blocks: BlockNodeConfig,
        signer: &'a SignatureKeyPair,
        check: CheckCoinKey<'a>,
        fresh: bool,
    ) -> io::Result<Self> {
        let check = config.coin_key_check(check);
        let BlockNodeConfig {
            start,
            initial_rules,
            initial_settings,
            capabilities,
        } = blocks;
        let z_ms = start.z_ms;
        let start = StartBlock::new(start.x_ms, start.id, start.content).map_err(invalid)?;
        let content = &start.content;
        if start.z_ms != z_ms
            || config.view.chain != content.chain
            || config.genesis != start.genesis(config.genesis.catalog.clone())
            || content.coin_keys.iter().any(|k| {
                k.subsets.iter().any(|s| {
                    s.commitment
                        .iter()
                        .any(|p| !p.is_identity() && !check(p.as_bytes()))
                })
            })
        {
            return Err(invalid(Error::InvalidGenesis));
        }
        // GenesisConfig binds dealers, keys and sharing subsets. Also check
        // their commitments against C before starting or resuming any round.
        if let Some(coin) = &config.coin {
            let specs: BTreeMap<_, _> = coin.specs.iter().map(|s| (&s.public_key, s)).collect();
            if coin.specs.len() != content.coin_keys.len()
                || content.coin_keys.iter().any(|key| {
                    let Some(spec) = specs.get(&key.public_key) else {
                        return true;
                    };
                    spec.dealer != key.dealer
                        || spec.subsets.len() != key.subsets.len()
                        || key.subsets.iter().any(|sharing| {
                            let digest = sharing.subset.digest(&content.chain);
                            spec.subsets.get(&digest).is_none_or(|s| {
                                s.subset != sharing.subset || s.commitment != sharing.commitment
                            })
                        })
                })
            {
                return Err(invalid(Error::InvalidGenesis));
            }
        }
        let mut anchor = start.id.0.to_vec();
        anchor.extend(start.x_ms.to_be_bytes());
        anchor.extend(content.digest().0);
        anchor.extend(serde_json::to_vec(&(&initial_rules, &initial_settings))?);
        let anchor = sha3_256_bytes(&anchor);
        let initial_view_matches = |start: &StartBlock, view: &TrustView| {
            start
                .content
                .validators
                .iter()
                .all(|v| v.validator_id() != view.owner || v.first_view.view() == view)
        };
        let mut state =
            BlockReplayState::new(start, initial_rules, initial_settings).map_err(invalid)?;
        let mut opened: Option<(CobaltV2BlockStore, BTreeMap<u64, Value>, ReproposalCache)> = None;
        let mut node = if fresh {
            if !initial_view_matches(&state.start, &config.view) {
                return Err(invalid(Error::InvalidView));
            }
            // Exclusive but unclaimed until the first snapshot. Both marker
            // names were checked under this lock before any cleanup.
            CobaltV2Node::create_new_with(dir.to_owned(), config, signer, check, |root| {
                CobaltV2BlockStore::prepare(root, anchor, &state)
            })?
        } else {
            // Verify the start anchor (bounded), full block store, tip chain
            // and snapshot compatibility under the exclusive directory lock
            // BEFORE startup can rewrite the runtime snapshot.
            CobaltV2Node::open_existing_with(
                dir.to_owned(),
                config,
                signer,
                check,
                |root, snap| {
                    let first_view = snap
                        .views
                        .first()
                        .ok_or_else(|| invalid(Error::InvalidView))?;
                    if !initial_view_matches(&state.start, first_view) {
                        return Err(invalid(Error::InvalidView));
                    }
                    let mut store = CobaltV2BlockStore::open(root, anchor)?;
                    let pending_publish = store.verify_replay(&mut state, anchor, check)?;
                    let listed = state
                        .listed()
                        .values()
                        .map(listed_value)
                        .collect::<io::Result<BTreeMap<_, _>>>()?;
                    if snap.final_block_z.is_some_and(|z| z > state.last_z_ms)
                        || snap.final_x_ms.is_some_and(|x| x > state.last_x_ms)
                        || !snap
                            .listed_amendments
                            .iter()
                            .all(|(slot, value)| listed.get(slot) == Some(value))
                    {
                        return Err(invalid(Error::InconsistentLog));
                    }
                    let mut cache = ReproposalCache::default();
                    let mut stale_pending = false;
                    if store.root.join(PENDING).try_exists()? {
                        let (pending, _) = store.read(PENDING, check)?;
                        if pending.height > state.last_height {
                            if Some(pending.height) != state.last_height.checked_add(1) {
                                return Err(invalid(Error::InconsistentLog));
                            }
                            cache = ReproposalCache::restore(pending);
                        } else {
                            stale_pending = true;
                        }
                    }
                    if let Some((block, tip_hash)) = pending_publish {
                        store.publish_final(&block, tip_hash)?;
                    }
                    if stale_pending {
                        store.clear_pending()?;
                    }
                    opened = Some((store, listed, cache));
                    Ok(())
                },
            )?
        };
        let (store, listed, cache) = if let Some(opened) = opened {
            opened
        } else {
            let store = CobaltV2BlockStore::open(dir, anchor)?;
            (store, BTreeMap::new(), ReproposalCache::default())
        };
        if state.last_height > 0 {
            node.mark_block_final_and_prune_at(state.last_x_ms, state.last_z_ms, listed)?;
        } else {
            node.mark_block_final_at(state.last_x_ms, state.last_z_ms, listed)?;
        }
        Ok(Self {
            node,
            state,
            capabilities,
            cache,
            store,
            check,
            halted: false,
        })
    }

    pub fn state(&self) -> &BlockReplayState {
        &self.state
    }

    /// Supply this validator's current time in milliseconds as the candidate
    /// block time X. This read neither advances time nor emits CHECKs.
    pub fn status(&self, now_ms: u64) -> io::Result<BlockStatus> {
        self.running()?;
        let first_incomplete = self.node.engine().first_incomplete_mark();
        Ok(BlockStatus {
            runtime: self.node.status(self.state.z_limit_ms(now_ms))?,
            remaining_block_time_ms: self
                .state
                .remaining_time_ms(now_ms, first_incomplete.map(|mark| mark.time_ms)),
            first_incomplete,
            clock_offset_ms: self.node.clock_offset_ms(now_ms),
        })
    }

    pub fn runtime(&self) -> &CobaltV2Node<'a> {
        &self.node
    }

    pub fn store_written_bytes(&self) -> u64 {
        self.node.store_written_bytes()
    }

    pub fn runtime_mut(&mut self) -> io::Result<&mut CobaltV2Node<'a>> {
        self.running()?;
        Ok(&mut self.node)
    }

    fn running(&self) -> io::Result<()> {
        if self.halted {
            return Err(io::Error::other(
                "Cobalt v2 block commit failed, reload required",
            ));
        }
        self.node.running()
    }

    /// A stopped clock window is a protocol outcome. A disk failure requires
    /// a reload, even if the rename might have succeeded.
    pub fn propose_block(&mut self, height: u64, x_ms: u64) -> io::Result<ProposeOutcome> {
        self.running()?;
        let previous = self.cache.pending().cloned();
        let result = self
            .cache
            .propose_block(self.node.engine(), &self.state, height, x_ms);
        // A late proof can replace the list at the same height. If the new
        // proposal is blocked, invalidate the stale file across restarts too.
        if self.cache.pending() != previous.as_ref() {
            self.halted = true;
            match self.cache.pending() {
                Some(block) => {
                    self.store.save(PENDING, block)?;
                }
                None => {
                    fs::remove_file(self.store.root.join(PENDING))?;
                    File::open(&self.store.root)?.sync_all()?;
                }
            }
            self.halted = false;
        }
        Ok(result)
    }

    pub fn may_vote(&self, block: &CobaltBlock) -> VoteOutcome {
        if self.running().is_err() {
            return VoteOutcome::Refuse(BlockVoteRefusal::ReloadRequired);
        }
        may_vote(self.node.engine(), &self.state, &self.capabilities, block)
    }

    /// Accept finality independently of this validator's vote. A slow node
    /// must still catch up with the chain and request the missing proofs.
    pub fn commit_block(&mut self, block: CobaltBlock) -> io::Result<AppliedBlockEffects> {
        self.running()?;
        let prepared = self
            .state
            .prepare(&block, Some(self.check))
            .map_err(invalid)?;
        self.halted = true;
        self.store
            .commit_final_block(&block)
            .and_then(|()| {
                self.node.mark_block_final_and_prune_at(
                    block.x_ms,
                    block.fields.z_ms,
                    prepared.values().iter().copied(),
                )
            })
            .and_then(|()| self.store.clear_pending())
            .map_err(|e| {
                io::Error::new(
                    e.kind(),
                    format!(
                        "Cobalt v2 commit at height {} failed, reload required ({e})",
                        block.height
                    ),
                )
            })?;
        let effects = prepared.apply();
        self.cache = ReproposalCache::default();
        self.halted = false;
        Ok(effects)
    }
}
