#![doc = include_str!("../README.md")]
mod digest;
pub use digest::{bare_root, wrap};
pub type Hash = [u8; 48];
pub type Result<T> = std::io::Result<T>;
fn bad(reason: &'static str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, reason)
}
#[cfg(feature = "storage-candidate")]
mod api;
#[cfg(feature = "storage-candidate")]
mod codec;
#[cfg(feature = "storage-candidate")]
mod pack;
#[cfg(feature = "storage-candidate")]
mod store;
#[cfg(feature = "storage-candidate")]
mod tree;
#[cfg(feature = "storage-candidate")]
pub use api::*;
#[cfg(feature = "storage-candidate")]
pub use store::{BuiltCheckpoint, Checkpoint, Engine};
#[cfg(feature = "storage-candidate")]
pub type Tip = (u64, Hash);
#[cfg(feature = "work-counts")]
pub mod work;
