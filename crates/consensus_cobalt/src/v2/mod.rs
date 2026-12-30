//! Cobalt v2 governance through block voting and replay.
//! The caller supplies keys, operator decisions, time, delivery and storage.

pub mod binary;
pub mod blocks;
pub mod broadcast;
pub mod handover;
pub mod slots;
pub use slots::{coin, sync};
pub mod start_state;
pub mod value;
pub mod view;
pub mod wire;

#[cfg(test)]
mod binary_tests;
#[cfg(test)]
mod blocks_tests;
#[cfg(test)]
mod handover_tests;
#[cfg(test)]
mod slots_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod value_tests;
