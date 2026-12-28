//! Verify the L1 seal of a v0 OP output, then walk back to the exact L2
//! receipt block. Neither committee votes nor an RPC head supply an L1 root.
use postfiat_bridge::{
    ethereum_beacon::{BeaconAnchor, BeaconHeader},
    ethereum_keccak256 as keccak,
    ethereum_state::verify_parent_header,
    verify_ethereum_receipt_log,
};
use postfiat_types::{
    BaseFinalityProof, BaseSettlement, ExternalLaneReleaseOperationV1, GenesisExternalLanePolicy,
};

fn l1_root(
    config: &BaseSettlement,
    proof: &BaseFinalityProof,
    chain: u64,
) -> Result<(), &'static str> {
    if config.registry == [0; 20] || proof.l1_receipts_root == [0; 32] {
        return Err("invalid L1 checkpoint");
    }
    let Some(b) = &proof.beacon else {
        return config
            .finalized_receipts_roots
            .contains(&proof.l1_receipts_root)
            .then_some(())
            .ok_or("untrusted L1 receipts root");
    };
    let anchor = config.beacon.as_ref().ok_or("no Ethereum bootstrap")?;
    if chain != 8453
        || anchor.slot == 0
        || anchor.beacon_root == [0; 32]
        || anchor.sync_committee_root == [0; 32]
        || anchor.vkey == [0; 32]
        || b.slot <= anchor.slot
        || b.block_number == 0
        || b.beacon_root == [0; 32]
    {
        return Err("invalid Ethereum bootstrap or transition");
    }
    let header = BeaconHeader {
        finalized: BeaconAnchor {
            slot: b.slot,
            beacon_root: b.beacon_root,
            sync_committee_root: b.sync_committee_root,
        },
        block_number: b.block_number,
        state_root: b.state_root,
        receipts_root: proof.l1_receipts_root,
        parent_hash: b.parent_hash,
    };
    let prior = BeaconAnchor {
        slot: anchor.slot,
        beacon_root: anchor.beacon_root,
        sync_committee_root: anchor.sync_committee_root,
    };
    let kind = "sp1-ethereum-mainnet-beacon-v1";
    let key = format!("0x{}", postfiat_crypto_provider::bytes_to_hex(&anchor.vkey));
    crate::verify_bounded_sp1_groth16_with_config(
        kind,
        kind,
        &key,
        4096,
        283,
        &b.proof,
        &header.public_values(&prior),
    )
    .map_err(|_| "invalid Ethereum consensus proof")
}

fn number(word: &[u8]) -> Result<u64, &'static str> {
    if word.len() != 32 || word[..24] != [0; 24] {
        return Err("invalid ABI uint64");
    }
    Ok(u64::from_be_bytes(word[24..].try_into().unwrap()))
}

pub fn verify(
    policy: &GenesisExternalLanePolicy,
    op: &ExternalLaneReleaseOperationV1,
) -> Result<(), &'static str> {
    let config = policy
        .settlement
        .as_ref()
        .ok_or("Base settlement not configured")?;
    let proof = op
        .finality
        .as_ref()
        .ok_or("missing finalized output proof")?;
    if proof.parents.len() > 256 || proof.output_header.len() > 4096 {
        return Err("oversized output proof");
    }
    l1_root(config, proof, policy.chain_id)?;
    let event = verify_ethereum_receipt_log(
        proof.l1_receipts_root,
        &proof.receipt,
        proof.log_index as usize,
    )
    .map_err(|_| "invalid L1 receipt")?;
    if event.emitter != config.registry
        || event.topics.len() != 2
        || event.topics[0] != keccak(b"OutputSealed(bytes32,uint64,uint64,uint64,uint64,uint64)")
        || event.data.len() != 160
        || number(&event.data[..32])? != policy.chain_id
    {
        return Err("wrong output seal");
    }
    let height = number(&event.data[32..64])?;
    let created = number(&event.data[64..96])?;
    let resolved = number(&event.data[96..128])?;
    let sealed = number(&event.data[128..])?;
    if created == 0
        || resolved < created
        || sealed < resolved
        || sealed
            .checked_sub(created)
            .is_none_or(|age| age < 7 * 86400)
    {
        return Err("unresolved challenge window");
    }
    let checkpoint = &op.proof.checkpoint_certificate.checkpoint;
    if checkpoint
        .block_number
        .checked_add(proof.parents.len() as u64)
        != Some(height)
    {
        return Err("wrong output height");
    }
    let mut hash = keccak(&proof.output_header);
    let child = BeaconHeader {
        block_number: height.checked_add(1).ok_or("height overflow")?,
        parent_hash: hash,
        state_root: [0; 32],
        receipts_root: [0; 32],
        finalized: BeaconAnchor {
            slot: 0,
            beacon_root: [0; 32],
            sync_committee_root: [0; 32],
        },
    };
    let mut block =
        verify_parent_header(&child, &proof.output_header).map_err(|_| "invalid output header")?;
    let output = keccak(
        &[
            [0; 32],
            block.state_root,
            proof.message_passer_storage_root,
            hash,
        ]
        .concat(),
    );
    if output != event.topics[1] {
        return Err("OP output root mismatch");
    }
    for parent in &proof.parents {
        hash = block.parent_hash;
        block = verify_parent_header(&block, parent).map_err(|_| "invalid Base ancestry")?;
    }
    if hash != checkpoint.block_hash || block.receipts_root != checkpoint.receipts_root {
        return Err("checkpoint differs from finalized Base block");
    }
    Ok(())
}
