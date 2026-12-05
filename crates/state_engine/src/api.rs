use crate::*;
use hmac::{Hmac, Mac};
use sha3::Sha3_384;
use std::{io, sync::Arc};
/// Supplied by the genesis authority. The expected digest includes the domain wrapper.
pub struct Origin {
    pub chain_id: Vec<u8>,
    pub genesis_digest: Hash,
    pub version: u32,
    pub parent_id: Hash,
    pub wrapped_root: Hash,
}
/// Local byte budgets for each journal record and the bounded staging work.
pub struct Limits {
    pub record: usize,
    pub stage: usize,
    pub resident: usize,
    pub leases: usize,
    pub disk_reserve: u64,
}
/// The attested origin and local limits. Budgets are in octets.
#[derive(Clone)]
pub struct Config {
    pub(crate) chain: Vec<u8>,
    pub(crate) genesis: Hash,
    pub(crate) version: u32,
    pub(crate) parent: Hash,
    pub(crate) expected: Hash,
    pub(crate) mac: Hmac<Sha3_384>,
    pub(crate) record_budget: usize,
    pub(crate) stage_budget: usize,
    pub(crate) resident_limit: usize,
    pub(crate) lease_limit: usize,
    pub(crate) disk_reserve: u64,
    pub(crate) usage: Arc<resources::Usage>,
    pub(crate) anchor: Option<Anchor>,
    pub(crate) hook: Option<Arc<IoHook>>,
    pub(crate) readers: Option<Arc<rayon::ThreadPool>>,
}
type IoHook = dyn Fn(&'static str) -> Result<()> + Send + Sync;
impl Config {
    pub fn new(origin: Origin, limits: Limits, seal_key: &[u8]) -> Result<Self> {
        let Origin {
            chain_id: chain,
            genesis_digest: genesis,
            version,
            parent_id: parent,
            wrapped_root: expected,
        } = origin;
        let Limits {
            record: record_budget,
            stage: stage_budget,
            resident: resident_limit,
            leases: lease_limit,
            disk_reserve,
        } = limits;
        if !(1..=64).contains(&chain.len()) || seal_key.len() != 32 || record_budget < 220 {
            return Err(bad("invalid chain ID, seal key or record limit"));
        }
        if lease_limit == 0 || stage_budget == 0 || resident_limit < stage_budget {
            return Err(bad("invalid resource limits"));
        }
        let mut mac = Hmac::<Sha3_384>::new_from_slice(seal_key).map_err(|_| bad("HMAC key"))?;
        mac.update(b"postfiat.transactional-store.value.v1\0\0\x08state_v1");
        Ok(Self {
            chain,
            genesis,
            version,
            parent,
            expected,
            mac,
            record_budget,
            stage_budget,
            resident_limit,
            lease_limit,
            disk_reserve,
            usage: Arc::default(),
            anchor: None,
            hook: None,
            readers: None,
        })
    }
    pub fn with_anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = Some(anchor);
        self
    }
    /// Use a separate bounded pool for blocking authenticated value reads.
    pub fn with_read_threads(mut self, threads: std::num::NonZeroUsize) -> Result<Self> {
        self.readers = Some(Arc::new(
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads.get())
                .build()
                .map_err(io::Error::other)?,
        ));
        Ok(self)
    }
    /// Optional observation/fault-injection point immediately after a storage operation.
    pub fn with_io_hook(
        mut self,
        hook: impl Fn(&'static str) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.hook = Some(Arc::new(hook));
        self
    }
    pub(crate) fn event(&self, name: &'static str) -> Result<()> {
        if let Some(h) = &self.hook {
            h(name)?
        }
        Ok(())
    }
}
pub enum Change {
    Put(Vec<u8>, Vec<u8>),
    Delete(Vec<u8>),
}
impl Change {
    pub(crate) fn parts(&self) -> (&[u8], Option<&[u8]>) {
        match self {
            Self::Put(k, v) => (k, Some(v)),
            Self::Delete(k) => (k, None),
        }
    }
}
/// Output of independent historical verification/execution supplied by the caller.
pub struct Block {
    pub height: u64,
    pub parent: Hash,
    pub id: Hash,
    pub version: u32,
    pub prior: Tip,
    pub due: bool,
    pub signed_root: Option<Hash>,
    pub receipts: Vec<Vec<u8>>,
    pub changes: Vec<Change>,
}
/// Identifies the exact damaged suffix for external reconciliation.
pub struct DamagedAppend {
    pub verified_tip: Tip,
    pub segment_first: u64,
    pub offset: u64,
    pub length: u64,
    pub sha256: [u8; 32],
}
/// Provision an authenticated, failure-independent service for this store and domain.
pub trait Witness: Send + Sync {
    fn current(&self) -> Result<Tip>;
    fn advance(&self, parent: Tip, child: Tip) -> Result<()>;
    /// Independent authenticated confirmation that this exact suffix is a
    /// single final append after the verified tip and contains no acknowledged data.
    fn confirm_damaged_append(&self, _append: &DamagedAppend) -> Result<bool> {
        Ok(false)
    }
}
/// A pinned immutable view. Dropping the handle releases its reader lease.
pub struct View {
    pub(crate) lease: Option<resources::Lease>,
    pub(crate) tree: tree::Tree,
    pub(crate) rows: u64,
    pub(crate) height: u64,
    pub(crate) id: Hash,
    pub(crate) version: u32,
    pub(crate) prior: Tip,
    pub(crate) config: Arc<Config>,
    pub(crate) generation: Arc<pack::Generation>,
}
impl View {
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            lease: None,
            tree: self.tree.clone(),
            rows: self.rows,
            height: self.height,
            id: self.id,
            version: self.version,
            prior: self.prior,
            config: self.config.clone(),
            generation: self.generation.clone(),
        }
    }
    pub fn height(&self) -> u64 {
        self.height
    }
    pub fn id(&self) -> Hash {
        self.id
    }
    pub fn root(&self) -> Hash {
        self.tree.digest()
    }
    pub fn wrapped(&self) -> Hash {
        wrap(
            &self.config.chain,
            &self.config.genesis,
            self.version,
            &self.root(),
        )
        .expect("validated chain ID")
    }
    pub fn checkpoint(&self) -> Tip {
        self.prior
    }
    pub fn rows(&self) -> u64 {
        self.rows
    }
    pub fn version(&self) -> u32 {
        self.version
    }
    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>> {
        let _reader = self.read_budget()?;
        codec::length(key.len())?;
        self.tree
            .find(key, &digest::hash(3, &[key]))?
            .map(|r| r.read(&self.config))
            .transpose()
    }
    fn read_budget(&self) -> Result<Option<resources::Memory>> {
        self.lease
            .as_ref()
            .map(|lease| {
                lease.available((self.height, self.id))?;
                self.config.memory(self.config.record_budget)
            })
            .transpose()
    }
    /// Visit canonical rows in key-hash order, verifying their seals and digests.
    pub fn visit(&self, mut f: impl FnMut(&[u8], &[u8]) -> Result<()>) -> Result<()> {
        let _reader = self.read_budget()?;
        self.tree.visit(&mut |r| f(&r.key, &r.read(&self.config)?))
    }
}

/// Provision outside the store after full archive verification.
#[derive(Clone)]
pub struct Anchor {
    pub chain_id: Vec<u8>,
    pub genesis_digest: Hash,
    pub height: u64,
    pub tip_id: Hash,
    pub manifest: [u8; 32],
}
