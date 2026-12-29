//! Cobalt v2, fixed views and democratic reliable broadcast.
//! The caller supplies keys, operator decisions, message delivery and storage.

pub mod broadcast;
pub mod view;
pub mod wire;

#[cfg(test)]
mod tests;
