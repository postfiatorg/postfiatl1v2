//! Shared wire format for the Ethereum mainnet header guest and PFTL execution.
//! Fixed-width fields avoid accepting alternate encodings of the same transition.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeaconAnchor {
    pub slot: u64,
    pub beacon_root: [u8; 32],
    pub sync_committee_root: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeaconHeader {
    /// Checkpoint finalizing this block, including when it is an ancestor.
    pub finalized: BeaconAnchor,
    pub block_number: u64,
    pub state_root: [u8; 32],
    pub receipts_root: [u8; 32],
    pub parent_hash: [u8; 32],
}

impl BeaconHeader {
    /// The guest pins Ethereum mainnet genesis and forks. Execution supplies
    /// its own current anchor when reconstructing the journal for verification.
    pub fn public_values(&self, prior: &BeaconAnchor) -> Vec<u8> {
        let mut out = b"postfiat.ethereum.mainnet.beacon.v1".to_vec();
        out.extend_from_slice(&prior.slot.to_be_bytes());
        out.extend_from_slice(&prior.beacon_root);
        out.extend_from_slice(&prior.sync_committee_root);
        out.extend_from_slice(&self.canonical_bytes());
        out
    }

    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(176);
        out.extend_from_slice(&self.finalized.slot.to_be_bytes());
        out.extend_from_slice(&self.finalized.beacon_root);
        out.extend_from_slice(&self.finalized.sync_committee_root);
        out.extend_from_slice(&self.block_number.to_be_bytes());
        out.extend_from_slice(&self.state_root);
        out.extend_from_slice(&self.receipts_root);
        out.extend_from_slice(&self.parent_hash);
        out
    }
}
