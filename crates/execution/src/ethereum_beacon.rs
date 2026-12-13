//! Standalone Ethereum mainnet header updater. No ledger schema or historical
//! dispatch changes. A route must explicitly select this source of finality.
use crate::verify_bounded_sp1_groth16_with_config;
pub use postfiat_bridge::ethereum_beacon::{BeaconAnchor, BeaconHeader};
use postfiat_bridge::{
    ethereum_state::{verify_account, verify_parent_header, VerifiedAccount},
    verify_ethereum_receipt_log, EthereumLogV1, EthereumProofError, EthereumReceiptProofV1,
};
use postfiat_crypto_provider::bytes_to_hex;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderError {
    InvalidBootstrap,
    InvalidHeader,
    NonMonotonic,
    InvalidProof,
    InvalidAncestry,
}

/// Only verified entries are exposed to applications. A relay-supplied
/// BeaconHeader alone cannot construct this handle.
#[derive(Debug, PartialEq, Eq)]
pub struct FinalizedHeader(BeaconHeader);

impl FinalizedHeader {
    pub fn header(&self) -> &BeaconHeader {
        &self.0
    }

    pub fn verify_account(
        &self,
        address: [u8; 20],
        account_proof: &[Vec<u8>],
    ) -> Result<VerifiedAccount, EthereumProofError> {
        verify_account(self.0.state_root, address, account_proof)
    }

    pub fn verify_receipt_log(
        &self,
        proof: &EthereumReceiptProofV1,
        log_index: usize,
    ) -> Result<EthereumLogV1, EthereumProofError> {
        verify_ethereum_receipt_log(self.0.receipts_root, proof, log_index)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct BeaconHeaderRegistry {
    program_vkey: String,
    anchor: BeaconAnchor,
    last_block: u64,
    capacity: NonZeroUsize,
    headers: BTreeMap<u64, FinalizedHeader>,
}

fn valid_anchor(anchor: &BeaconAnchor) -> bool {
    anchor.slot != 0 && anchor.beacon_root != [0; 32] && anchor.sync_committee_root != [0; 32]
}

impl BeaconHeaderRegistry {
    /// All inputs must be governed configuration, never fields of a proof.
    /// The bootstrap fixes a lower bound and cannot itself authorize a read.
    pub fn new(
        program_vkey: [u8; 32],
        anchor: BeaconAnchor,
        block_number: u64,
        capacity: NonZeroUsize,
    ) -> Result<Self, HeaderError> {
        if !valid_anchor(&anchor) || block_number == 0 || program_vkey == [0; 32] {
            return Err(HeaderError::InvalidBootstrap);
        }
        Ok(Self {
            program_vkey: format!("0x{}", bytes_to_hex(&program_vkey)),
            anchor,
            last_block: block_number,
            capacity,
            headers: BTreeMap::new(),
        })
    }

    pub fn anchor(&self) -> BeaconAnchor {
        self.anchor
    }

    pub fn get_header(&self, block_number: u64) -> Option<&FinalizedHeader> {
        self.headers.get(&block_number)
    }

    /// Canonical commitment for a future replicated-state binding. The key
    /// string is fixed width and the map iterates by increasing block number.
    pub fn state_commitment(&self) -> [u8; 32] {
        let mut bytes = b"postfiat.ethereum.mainnet.registry.v1".to_vec();
        bytes.extend_from_slice(self.program_vkey.as_bytes());
        bytes.extend_from_slice(&(self.capacity.get() as u64).to_be_bytes());
        bytes.extend_from_slice(&self.anchor.slot.to_be_bytes());
        bytes.extend_from_slice(&self.anchor.beacon_root);
        bytes.extend_from_slice(&self.anchor.sync_committee_root);
        bytes.extend_from_slice(&self.last_block.to_be_bytes());
        for header in self.headers.values() {
            bytes.extend_from_slice(&header.0.canonical_bytes());
        }
        postfiat_bridge::ethereum_keccak256(&bytes)
    }

    /// Rebuild the guest's exact journal from the current anchor and candidate.
    /// A stale proof cannot extend a different branch or replace either root.
    /// Include intermediate execution headers newest first. A relay cannot
    /// silently omit the block containing an event between two checkpoints.
    pub fn update(
        &mut self,
        header: BeaconHeader,
        parents: &[Vec<u8>],
        proof: &[u8],
    ) -> Result<(), HeaderError> {
        const KIND: &str = "sp1-ethereum-mainnet-beacon-v1";
        self.verify_and_commit(header, parents, |key, journal| {
            verify_bounded_sp1_groth16_with_config(KIND, KIND, key, 4096, 283, proof, journal)
                .map_err(|_| HeaderError::InvalidProof)
        })
    }

    fn verify_and_commit(
        &mut self,
        header: BeaconHeader,
        parents: &[Vec<u8>],
        verify: impl FnOnce(&str, &[u8]) -> Result<(), HeaderError>,
    ) -> Result<(), HeaderError> {
        if header.finalized.slot <= self.anchor.slot || header.block_number <= self.last_block {
            return Err(HeaderError::NonMonotonic);
        }
        if !valid_anchor(&header.finalized)
            || header.finalized.beacon_root == self.anchor.beacon_root
            || header.state_root == [0; 32]
            || header.receipts_root == [0; 32]
            || header.parent_hash == [0; 32]
        {
            return Err(HeaderError::InvalidHeader);
        }
        // Bound each operation and never cross the last committed height.
        // Gaps larger than a batch require an earlier checkpoint first.
        const MAX_BATCH: u64 = 256;
        let span = header.block_number - self.last_block;
        if span > MAX_BATCH || span > self.capacity.get() as u64 || parents.len() as u64 != span - 1
        {
            return Err(HeaderError::InvalidAncestry);
        }
        let mut batch = Vec::with_capacity(parents.len() + 1);
        let mut child = header;
        batch.push(child);
        for encoded in parents {
            child =
                verify_parent_header(&child, encoded).map_err(|_| HeaderError::InvalidAncestry)?;
            batch.push(child);
        }
        verify(&self.program_vkey, &header.public_values(&self.anchor))?;
        self.anchor = header.finalized;
        self.last_block = header.block_number;
        for entry in batch {
            self.headers
                .insert(entry.block_number, FinalizedHeader(entry));
        }
        while self.headers.len() > self.capacity.get() {
            self.headers.pop_first();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
