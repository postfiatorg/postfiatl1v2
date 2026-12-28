#![doc = include_str!("../README.md")]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]
#![cfg_attr(not(test), deny(clippy::expect_used))]
mod digest;
pub use digest::{bare_root, wrap};
pub type Hash = [u8; 48];
pub type Result<T> = std::io::Result<T>;
fn bad(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, reason)
}
mod api;
mod codec;
mod migrate;
mod pack;
mod reads;
mod resources;
mod store;
mod tree;
pub use api::*;
pub use resources::MemoryUsage;
pub use store::{BuiltCheckpoint, Checkpoint, Engine, Publication};
pub type Tip = (u64, Hash);
#[cfg(feature = "work-counts")]
pub mod work;
