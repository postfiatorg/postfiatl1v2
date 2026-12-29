//! Cobalt v2 governance through slot ratification and full knowledge.
//! The caller supplies keys, operator decisions, time, delivery and storage.

pub mod binary;
pub mod broadcast;
pub mod slots;
pub use slots::{coin, sync};
pub mod value;
pub mod view;
pub mod wire;

#[cfg(test)]
mod binary_tests;
#[cfg(test)]
mod slots_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod value_tests;
