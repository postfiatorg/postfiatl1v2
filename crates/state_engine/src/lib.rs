//! Standalone Part S state storage. See the crate README for the durability contract.
mod codec;
mod pack;
mod store;
mod tree;
#[cfg(feature = "work-counts")]
pub mod work;
use hmac::{Hmac, Mac};
use sha3::Sha3_384;
use std::{io, path::PathBuf, sync::Arc};
pub use store::{BuiltCheckpoint, Checkpoint, Engine};
pub use tree::wrap;
pub type Hash = [u8; 48];
pub type Tip = (u64, Hash);
pub type Result<T> = io::Result<T>;
pub(crate) fn bad(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}
/// The attested origin and local limits. Budgets are in octets.
#[derive(Clone)]
pub struct Config {
    chain: Vec<u8>,
    genesis: Hash,
    version: u32,
    parent: Hash,
    expected: Hash,
    mac: Hmac<Sha3_384>,
    record_budget: usize,
    stage_budget: usize,
    hook: Option<Arc<IoHook>>,
    readers: Option<Arc<rayon::ThreadPool>>,
}
type IoHook = dyn Fn(&'static str) -> Result<()> + Send + Sync;
impl Config {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        chain: Vec<u8>,
        genesis: Hash,
        version: u32,
        parent: Hash,
        expected: Hash,
        seal_key: Vec<u8>,
        record_budget: usize,
        stage_budget: usize,
    ) -> Result<Self> {
        u16::try_from(chain.len()).map_err(|_| bad("chain ID length"))?;
        let mut mac = Hmac::<Sha3_384>::new_from_slice(&seal_key).map_err(|_| bad("HMAC key"))?;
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
            hook: None,
            readers: None,
        })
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
    fn event(&self, name: &'static str) -> Result<()> {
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
    fn parts(&self) -> (&[u8], Option<&[u8]>) {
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
/// Bind an authenticated, failure-independent service to this store/domain before use.
/// The caller provisions the origin once. An existing witness must never be reset.
pub trait Witness: Send + Sync {
    fn current(&self) -> Result<Tip>;
    fn advance(&self, parent: Tip, child: Tip) -> Result<()>;
}
/// A pinned, immutable view. Clones share the root and keep its backing files leased.
#[derive(Clone)]
pub struct View {
    tree: tree::Tree,
    rows: u64,
    height: u64,
    id: Hash,
    version: u32,
    prior: Tip,
    config: Arc<Config>,
    generation: Arc<PathBuf>,
}
impl View {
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
        self.tree
            .find(key, &tree::hash(3, &[key]))?
            .map(|r| r.read(&self.config))
            .transpose()
    }
    /// Visit canonical rows in key-hash order, verifying their seals and digests.
    pub fn visit(&self, mut f: impl FnMut(&[u8], &[u8]) -> Result<()>) -> Result<()> {
        self.tree.visit(&mut |r| f(&r.key, &r.read(&self.config)?))
    }
}
