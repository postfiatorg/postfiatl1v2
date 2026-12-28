//! Offline governance for a lost committee. This verifier cannot issue a
//! block certificate, reset a lock or mutate the chain being recovered.
use postfiat_crypto_provider::{
    hash_hex, ml_dsa_65_validate_public_key, ml_dsa_65_verify_with_context,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const CONTEXT: &[u8] = b"postfiat.governance.halt-rescue.v1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    pub chain_id: String,
    pub genesis: String,
    pub height: u64,
    pub block_id: String,
    pub state_root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RescuePlan {
    pub checkpoint: Checkpoint,
    pub successor_chain_id: String,
    pub successor_genesis: String,
    pub recovery_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub position: u16,
    pub signature: Vec<u8>,
}

impl RescuePlan {
    pub fn signing_bytes(&self, council: &[Vec<u8>]) -> Result<Vec<u8>, &'static str> {
        if !(4..=128).contains(&council.len())
            || council.iter().collect::<BTreeSet<_>>().len() != council.len()
            || council
                .iter()
                .any(|pk| ml_dsa_65_validate_public_key(pk).is_err())
        {
            return Err("invalid independent recovery council");
        }
        let roster = serde_json::to_vec(council).map_err(|_| "invalid council")?;
        serde_json::to_vec(&(hash_hex("postfiat.rescue.council.v1", &roster), self))
            .map_err(|_| "invalid rescue plan")
    }

    /// All trust anchors here come from the operator's pinned policy and
    /// locally verified finality, never from the submitted witness.
    pub fn verify(
        &self,
        checkpoint: &Checkpoint,
        expected_epoch: u64,
        council: &[Vec<u8>],
        successor: &postfiat_types::Genesis,
        approvals: &[Approval],
    ) -> Result<(), &'static str> {
        if &self.checkpoint != checkpoint
            || checkpoint.height == 0
            || expected_epoch == 0
            || self.recovery_epoch != expected_epoch
            || self.successor_chain_id == checkpoint.chain_id
            || self.successor_chain_id.is_empty()
            || self.successor_chain_id != successor.chain_id
            || self.successor_genesis != postfiat_execution::genesis_hash(successor)
        {
            return Err("recovery domain, epoch or checkpoint mismatch");
        }
        let message = self.signing_bytes(council)?;
        if approvals.len() < council.len() * 2 / 3 + 1
            || approvals.len() > council.len()
            || approvals.windows(2).any(|w| w[0].position >= w[1].position)
        {
            return Err("recovery approvals must form an ordered distinct quorum");
        }
        for approval in approvals {
            let pk = council
                .get(usize::from(approval.position))
                .ok_or("unknown recovery signer")?;
            if !ml_dsa_65_verify_with_context(pk, &message, &approval.signature, CONTEXT) {
                return Err("invalid recovery signature");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_crypto_provider::{ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context};
    #[test]
    fn wc1_halt_rescue_requires_independent_quorum_and_new_domain() {
        let keys: Vec<_> = (0..4)
            .map(|i| ml_dsa_65_keygen_from_seed(&[i; 32]))
            .collect();
        let council: Vec<_> = keys.iter().map(|k| k.public_key.clone()).collect();
        let tip = Checkpoint {
            chain_id: "halted".into(),
            genesis: "11".repeat(48),
            height: 8,
            block_id: "22".repeat(48),
            state_root: "33".repeat(48),
        };
        let successor = postfiat_types::Genesis::new("restarted");
        let mut plan = RescuePlan {
            checkpoint: tip.clone(),
            successor_chain_id: successor.chain_id.clone(),
            successor_genesis: postfiat_execution::genesis_hash(&successor),
            recovery_epoch: 1,
        };
        let message = plan.signing_bytes(&council).unwrap();
        let mut votes: Vec<_> = keys
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, key)| Approval {
                position: i as u16,
                signature: ml_dsa_65_sign_with_context(&key.private_key, &message, CONTEXT)
                    .unwrap(),
            })
            .collect();
        plan.verify(&tip, 1, &council, &successor, &votes).unwrap();
        assert!(plan
            .verify(&tip, 1, &council, &successor, &votes[..2])
            .is_err());
        assert!(plan.verify(&tip, 2, &council, &successor, &votes).is_err());
        votes[2] = votes[0].clone();
        assert!(plan.verify(&tip, 1, &council, &successor, &votes).is_err());
        plan.successor_chain_id = tip.chain_id.clone();
        assert!(plan.verify(&tip, 1, &council, &successor, &votes).is_err());
    }
}
