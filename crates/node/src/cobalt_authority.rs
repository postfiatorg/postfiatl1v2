//! Validator authorization is independent of block finality. The release pin is
//! compiled into the client. No configuration or transaction can set it.
use super::*;
use postfiat_types::{
    solana_exit::{TESTNET_CHAIN, TESTNET_GENESIS},
    validator_profile::{Approval, ValidatorEpoch},
};

const RELEASE: Option<u64> = None;
pub const CONTEXT: &[u8] = b"postfiat-l1-v2/validator-decision/v1";

fn selected(chain: &str, digest: &str, height: u64, release: Option<u64>) -> bool {
    release.is_some_and(|h| h != 0 && height >= h)
        && chain == TESTNET_CHAIN
        && digest == TESTNET_GENESIS
}

pub fn active(g: &Genesis, height: u64) -> bool {
    RELEASE.is_some_and(|h| height >= h && selected(&g.chain_id, &genesis_hash(g), height, RELEASE))
}

#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Purpose {
    Approve,
    Ready,
}

/// The parent and next nonce come from the finalized prefix. Signers and
/// verifiers use the same statement, with separate old and new committee roles.
pub struct Statement<'a> {
    epoch: &'a ValidatorEpoch,
    digest: [u8; 48],
}

impl<'a> Statement<'a> {
    pub fn new(
        g: &Genesis,
        state: &GovernanceState,
        height: u64,
        parent: &str,
        unsigned: &GovernanceActionBatch,
        epoch: &'a ValidatorEpoch,
        purpose: Purpose,
    ) -> io::Result<Self> {
        let hash = g
            .root_account_hash
            .ok_or_else(|| invalid_data("missing chain hash"))?;
        let nonce = state
            .profile_governance_nonce
            .checked_add(1)
            .ok_or_else(|| invalid_data("governance nonce overflow"))?;
        if height == 0
            || parent.len() != 96
            || bytes_to_hex(&hex_to_bytes(parent).map_err(invalid_data)?) != parent
        {
            return Err(invalid_data("invalid governance parent or slot"));
        }
        let bytes = serde_json::to_vec(&(
            "postfiat.validator.decision.v1",
            purpose,
            &g.chain_id,
            genesis_hash(g),
            g.protocol_version,
            height,
            parent,
            nonce,
            state.authority_mode,
            epoch.number,
            bytes_to_hex(&epoch.digest(hash).map_err(invalid_data)?),
            epoch.scheme.algorithm_id(),
            unsigned,
        ))?;
        Ok(Self {
            epoch,
            digest: hash.digest(&[&bytes]),
        })
    }

    pub fn message(&self, position: u16) -> io::Result<Vec<u8>> {
        let member = self
            .epoch
            .members
            .get(usize::from(position))
            .ok_or_else(|| invalid_data("unknown governance voter"))?;
        let mut msg = self.digest.to_vec();
        msg.extend(position.to_be_bytes());
        msg.extend(member.validator_id.as_bytes());
        Ok(msg)
    }

    pub fn verify(&self, signatures: &[Approval], minimum: usize) -> io::Result<()> {
        let n = self.epoch.members.len();
        let q = bft_quorum_threshold(n).map_err(invalid_data)?.max(minimum);
        if signatures.len() < q
            || signatures.len() > n
            || signatures
                .windows(2)
                .any(|p| p[0].position >= p[1].position)
        {
            return Err(invalid_data("invalid validator decision quorum"));
        }
        let scheme = self.epoch.scheme;
        for proof in signatures {
            let msg = self.message(proof.position)?;
            let key = self.epoch.members[usize::from(proof.position)].key(scheme);
            if proof.signature.len() != 2 * scheme.signature_len() {
                return Err(invalid_data("invalid validator decision signature length"));
            }
            let signature = hex_to_bytes(&proof.signature).map_err(invalid_data)?;
            if bytes_to_hex(&signature) != proof.signature {
                return Err(invalid_data("noncanonical validator decision signature"));
            }
            postfiat_crypto_provider::signature::verify(
                scheme,
                &hex_to_bytes(key).map_err(invalid_data)?,
                CONTEXT,
                &msg,
                &signature,
            )
            .map_err(|_| invalid_data("invalid validator decision signature"))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_is_exact_and_disabled_by_default() {
        assert!(!selected(TESTNET_CHAIN, TESTNET_GENESIS, u64::MAX, None));
        assert!(!selected(TESTNET_CHAIN, TESTNET_GENESIS, 9, Some(10)));
        assert!(selected(TESTNET_CHAIN, TESTNET_GENESIS, 10, Some(10)));
        assert!(!selected("other", TESTNET_GENESIS, 11, Some(10)));
        assert!(!selected(TESTNET_CHAIN, "other", 11, Some(10)));
    }

    #[cfg(feature = "new-devnet-accounts")]
    mod fixture {
        include!("../../types/test_support/validator_registrations.rs");
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn validator_decision_is_exact_and_role_bound() {
        use postfiat_types::root_accounts::ChainHash;
        let mut g = Genesis::for_new_chain(TESTNET_CHAIN, 6);
        g.root_account_hash = Some(ChainHash::Sha3_384);
        g.ledger_engine_activation_height = Some(1);
        g.ledger_engine_row_version = Some(1);
        g.ordered_history_v2_activation_height = Some(1);
        g.replicated_state_v2_activation_height = Some(0);
        g.governance_bft_quorum_v1_activation_height = Some(1);
        g.block_clock_activation_height = Some(1);
        let (_, keys) = fixture::register(&mut g).unwrap();
        let epoch = g
            .validator_profile
            .as_ref()
            .unwrap()
            .epoch_at(&[], 10)
            .unwrap();
        let state = GovernanceState::new(6);
        let batch = GovernanceActionBatch::new("test", vec![]);
        let parent = "ab".repeat(48);
        let issue =
            |g: &Genesis, s: &GovernanceState, h, p: &str, b: &GovernanceActionBatch, role| {
                Statement::new(g, s, h, p, b, &epoch, role).unwrap()
            };
        let statement = issue(&g, &state, 10, &parent, &batch, Purpose::Approve);
        let mut proofs = keys
            .iter()
            .enumerate()
            .map(|(i, (key, _, _))| {
                let position = i as u16;
                Approval {
                    position,
                    signature: bytes_to_hex(
                        &postfiat_crypto_provider::signature::sign(
                            key.scheme,
                            &key.private_key,
                            CONTEXT,
                            &statement.message(position).unwrap(),
                        )
                        .unwrap(),
                    ),
                }
            })
            .collect::<Vec<_>>();
        for n in 0..=6 {
            assert_eq!(statement.verify(&proofs[..n], 0).is_ok(), n >= 5);
            assert_eq!(statement.verify(&proofs[..n], 6).is_ok(), n == 6);
        }
        let mut other = g.clone();
        other.chain_id.push('x');
        let mut stale = state.clone();
        stale.profile_governance_nonce = 1;
        let different = GovernanceActionBatch::new("other", vec![]);
        for changed in [
            issue(&g, &state, 10, &parent, &batch, Purpose::Ready),
            issue(&other, &state, 10, &parent, &batch, Purpose::Approve),
            issue(&g, &stale, 10, &parent, &batch, Purpose::Approve),
            issue(&g, &state, 11, &parent, &batch, Purpose::Approve),
            issue(&g, &state, 10, &"cd".repeat(48), &batch, Purpose::Approve),
            issue(&g, &state, 10, &parent, &different, Purpose::Approve),
        ] {
            assert!(changed.verify(&proofs, 0).is_err());
        }
        proofs[1] = proofs[0].clone();
        assert!(statement.verify(&proofs, 0).is_err());
    }
}
