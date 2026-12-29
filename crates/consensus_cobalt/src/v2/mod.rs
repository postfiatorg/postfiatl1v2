//! Cobalt v2, fixed views, democratic reliable broadcast, binary and value agreement.
//! The caller supplies keys, operator decisions, coins, delivery and storage.

pub mod binary;
pub mod broadcast;
pub mod value;
pub mod view;
pub mod wire;

#[cfg(test)]
mod binary_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod value_tests;
