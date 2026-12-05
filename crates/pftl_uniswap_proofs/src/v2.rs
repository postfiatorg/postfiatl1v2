//! Ethereum export proof. A verified segment starts with an authority which the
//! contract must authenticate against its own checkpoint, including the epoch.
use super::*;
use postfiat_pfusdc_proofs::{verify_pftl_finality_segment, RegistryAuthorizationEpoch};
use sha3::Sha3_384;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "proof_kind", rename_all = "snake_case")]
pub enum ExportProofInput {
    Receipt {
        target_payload_json: String,
        witness: Box<PftlUniswapReceiptProofWitnessV1>,
        base_route_config_digest: String,
    },
    Checkpoint {
        target_payload_json: String,
        witness: Box<PftlUniswapCheckpointProofWitnessV1>,
    },
}

/// Wrap the existing route configuration digest when registering a route for
/// this guest. Both fees are unsigned 32-bit big-endian basis-point values.
pub fn export_route_config_digest(base: &[u8; 48], issue: u32, redeem: u32) -> [u8; 48] {
    let mut hash = Sha3_384::new();
    hash.update(b"postfiat.pftl_uniswap.export_route.v2\0");
    hash.update(base);
    hash.update(issue.to_be_bytes());
    hash.update(redeem.to_be_bytes());
    hash.finalize().into()
}

pub(super) fn verify_fees(
    base: &str,
    policy: &postfiat_types::PftlUniswapPrimaryMarketPolicyV2,
    committed: &str,
) -> Result<[u8; 32], String> {
    policy.validate()?;
    let base = hex48("base route", base)?;
    let digest = export_route_config_digest(
        &base,
        policy.issue_multiplier_bps,
        policy.redeem_multiplier_bps,
    );
    if digest != hex48("route configuration", committed)? {
        return Err("export multipliers disagree with route configuration".into());
    }
    Ok(Keccak256::digest(base).into())
}

/// Open the archive commitment in each signed precommit. The outer header's
/// batch kind alone is not a signed discriminator. Interior steps carry the
/// archive text in the existing governance_payload_json field.
fn verify_batch_kinds(
    chain_id: &str,
    genesis: &str,
    protocol: u32,
    steps: &[PfUsdcEgressFinalityStepV1],
    target: &BlockRecord,
    target_payload: &str,
) -> Result<(), String> {
    let open = |block: &BlockRecord, payload: &str| -> Result<(), String> {
        let header = &block.header;
        let signed = header
            .consensus_v2_commit
            .as_ref()
            .and_then(|commit| commit.precommit_qc.block.as_ref())
            .ok_or("missing signed archive commitment")?;
        let encoded = serde_json::to_vec(&(
            chain_id,
            genesis,
            protocol,
            &header.batch_kind,
            &header.batch_id,
            payload,
        ))
        .map_err(|error| error.to_string())?;
        if postfiat_crypto_provider::hash_hex("postfiat.batch_archive_payload.v1", &encoded)
            != signed.payload_hash
        {
            return Err("archive payload differs from signed block".into());
        }
        Ok(())
    };
    open(target, target_payload)?;
    if target.header.batch_kind == "governance" {
        return Err("governance must be interior to a checkpoint segment".into());
    }
    for step in steps {
        // A supplied transition already had its exact payload and authorization
        // verified by the finality segment verifier.
        if step.next_committee.is_empty() {
            open(&step.block, &step.governance_payload_json)?;
            if step.block.header.batch_kind == "governance" {
                let batch: postfiat_types::GovernanceActionBatch =
                    serde_json::from_str(&step.governance_payload_json)
                        .map_err(|error| error.to_string())?;
                if !batch.validator_registry_updates.is_empty() {
                    return Err("registry update requires a verified committee transition".into());
                }
            }
        }
    }
    Ok(())
}

struct Segment {
    commitment: [u8; 32],
    start_authority: [u8; 32],
    end_authority: [u8; 32],
    prior_height: u64,
}

impl Segment {
    // All block IDs, epochs and roots here come from the already-verified segment.
    fn new(
        steps: &[PfUsdcEgressFinalityStepV1],
        target: &BlockRecord,
        epoch: u64,
        root: [u8; 32],
        transition: [u8; 32],
    ) -> Result<Self, String> {
        let first_height = steps
            .first()
            .map_or(target.header.height, |s| s.block.header.height);
        let prior_height = first_height.checked_sub(1).ok_or("zero segment height")?;
        let mut height = prior_height;
        let mut hash = Keccak256::new();
        for block in steps
            .iter()
            .map(|s| &s.block)
            .chain(std::iter::once(target))
        {
            height = height.checked_add(1).ok_or("segment height overflow")?;
            if block.header.height != height {
                return Err("non-contiguous segment heights".into());
            }
            hash.update(hex48("segment block", &block.header.block_hash)?);
        }
        let first_epoch = steps.first().map_or(epoch, |s| s.committee_epoch);
        let start_root = if transition == <[u8; 32]>::from(Keccak256::digest([])) {
            root
        } else {
            transition
        };
        let authority = |epoch: u64, root: [u8; 32]| -> [u8; 32] {
            Keccak256::new()
                .chain_update(epoch.to_be_bytes())
                .chain_update(root)
                .finalize()
                .into()
        };
        Ok(Self {
            commitment: hash.finalize().into(),
            prior_height,
            start_authority: authority(first_epoch, start_root),
            end_authority: authority(epoch, root),
        })
    }

    fn append_authorities(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.start_authority);
        out.extend_from_slice(&self.end_authority);
        push_u256_u64(out, self.prior_height);
    }
}

impl ExportProofInput {
    pub fn verify(&self) -> Result<Vec<u8>, String> {
        match self {
            Self::Receipt {
                witness,
                base_route_config_digest,
                target_payload_json,
            } => {
                let mut v = verify_pftl_uniswap_receipt_witness_v2(witness)?;
                let route = &witness.route_state_after;
                let base_commitment = verify_fees(
                    base_route_config_digest,
                    &route
                        .v2
                        .as_ref()
                        .ok_or("missing policy")?
                        .primary_market_policy,
                    &route.route_config_digest,
                )?;
                verify_batch_kinds(
                    &witness.chain_id,
                    &witness.genesis_hash,
                    witness.protocol_version,
                    &witness.finality_ancestry,
                    &witness.block,
                    target_payload_json,
                )?;
                let segment = Segment::new(
                    &witness.finality_ancestry,
                    &witness.block,
                    witness.committee_epoch,
                    v.committee_root_commitment,
                    v.committee_transition_commitment,
                )?;
                // A source packet can occur in different receipt trees. The
                // replay key excludes the tree, checkpoint and proof nullifier.
                let receipt_id: [u8; 32] = Keccak256::new()
                    .chain_update(b"postfiat.pftl_uniswap.export_id.v2\0")
                    .chain_update(v.pftl_chain_id_hash)
                    .chain_update(v.pftl_genesis_hash_commitment)
                    .chain_update(v.route_id_commitment)
                    .chain_update(hex48(
                        "source packet",
                        &witness.mint_packet.source_packet_hash,
                    )?)
                    .chain_update(v.destination_chain_id.to_be_bytes())
                    .chain_update(v.controller)
                    .chain_update(v.wrapped_token)
                    .chain_update(v.recipient)
                    .chain_update(v.mint_amount_atoms.to_be_bytes())
                    .finalize()
                    .into();
                v.proof_program_version = 2;
                let mut out = v.abi_encode();
                // V2 extends the static V1 tuple. Keep these words in the
                // same order as ReceiptPublicValues in the Solidity verifier.
                out.extend_from_slice(&segment.commitment);
                out.extend_from_slice(&receipt_id);
                segment.append_authorities(&mut out);
                out.extend_from_slice(&base_commitment);
                Ok(out)
            }
            Self::Checkpoint {
                witness,
                target_payload_json,
            } => {
                validate_checkpoint_witness_bounds(witness)?;
                // The chain numbers a block's committee domain and the
                // governance authorization of an update in that block one
                // apart. This guest follows the chain.
                let finalized = verify_pftl_finality_segment(
                    &witness.chain_id,
                    &witness.genesis_hash,
                    witness.protocol_version,
                    &witness.prior_checkpoint_block_id,
                    &witness.finality_ancestry,
                    &witness.block,
                    witness.committee_epoch,
                    &witness.committee,
                    RegistryAuthorizationEpoch::ActivatedBelowProposal,
                )?;
                let root = keccak_hex48("committee", &finalized.committee_root)?;
                verify_batch_kinds(
                    &witness.chain_id,
                    &witness.genesis_hash,
                    witness.protocol_version,
                    &witness.finality_ancestry,
                    &witness.block,
                    target_payload_json,
                )?;
                let segment = Segment::new(
                    &witness.finality_ancestry,
                    &witness.block,
                    witness.committee_epoch,
                    root,
                    optional_hex48_commitment("transition", &finalized.transition_start_root)?,
                )?;
                let mut v = checkpoint_public_values(witness, &finalized)?;
                v.proof_program_version = 2;
                let mut out = v.abi_encode();
                out.extend_from_slice(&segment.commitment);
                segment.append_authorities(&mut out);
                Ok(out)
            }
        }
    }
}
