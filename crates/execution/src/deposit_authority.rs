//! Root account authority for an ordered account-to-object deposit.
use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_types::{
    root_accounts::{deposit, ChainHash, RootAddress, ROOT},
    Account, LedgerState,
};

/// A detached witness carries the current signing key, while the original
/// key still determines the account address after every rotation.
pub(super) fn root_matches(hash: ChainHash, account: &Account, signer_hex: &str) -> bool {
    let origin = match &account.root_authority {
        Some(a) if a.active_root() == signer_hex => &a.root_public_key_hex,
        Some(_) => return false,
        None => signer_hex,
    };
    postfiat_crypto_provider::hex_to_bytes(origin).is_ok_and(|bytes| {
        bytes
            .as_slice()
            .try_into()
            .is_ok_and(|key| RootAddress::derive(hash, key).to_string() == account.address)
    })
}

pub(crate) struct VerifiedDeposit {
    root_key: String,
    hash: ChainHash,
    intent: [u8; 48],
}

impl VerifiedDeposit {
    #[allow(clippy::too_many_arguments)]
    pub fn verify(
        hash: ChainHash,
        ledger: &LedgerState,
        source: &str,
        key: &[u8],
        body: &[u8],
        encoded: &[u8],
        height: u64,
        sequence: u64,
        legacy_fee: Option<u64>,
    ) -> Option<Self> {
        let witness = deposit::DepositWitness::decode(encoded).ok()?;
        let dual = witness.everyday.is_some();
        let account = ledger.account(source)?;
        let authority = account.root_authority.as_ref();
        let root = bytes_to_hex(witness.root_key);
        if !root_matches(hash, account, &root)
            || authority.map_or(0, |a| a.epoch) != witness.epoch
            || authority.map_or(0, |a| a.root_sequence()).checked_add(1)? != sequence
            || dual == ledger.requires_account_recovery(account, height)
        {
            return None;
        }
        // V1 has already priced the full primary transaction, including its witness.
        if let Some(fee) = legacy_fee {
            let signed_size = body.len().checked_add(encoded.len())?;
            let minimum = u64::try_from(signed_size.div_ceil(crate::TRANSFER_FEE_BYTE_QUANTUM))
                .ok()?
                .checked_mul(crate::TRANSFER_FEE_PER_QUANTUM)?
                .checked_add(
                    postfiat_types::root_accounts::ROOT_VERIFY_FEE
                        + witness.everyday.map_or(0, |s| {
                            if s.len() == ROOT.signature_len() {
                                postfiat_types::root_accounts::ROOT_VERIFY_FEE
                            } else {
                                1
                            }
                        }),
                )?;
            if fee < minimum {
                return None;
            }
        }
        if let Some(day) = witness.everyday {
            let scheme =
                postfiat_types::root_accounts::everyday_scheme(&authority?.everyday_scheme)?;
            if !ledger.allows_appointment(scheme, height)
                || account.public_key_hex.as_deref() != Some(bytes_to_hex(key).as_str())
            {
                return None;
            }
            signature::verify(
                scheme,
                key,
                deposit::CONTEXT,
                &deposit::signing_bytes(body, witness.epoch, true, 0),
                day,
            )
            .ok()?;
        } else if key != witness.root_key {
            return None;
        }
        let message = deposit::signing_bytes(body, witness.epoch, dual, u8::from(dual));
        signature::verify(
            ROOT,
            witness.root_key,
            deposit::CONTEXT,
            &message,
            witness.root,
        )
        .ok()?;
        Some(Self {
            root_key: root,
            hash,
            intent: hash.intent_digest(&witness.intent_body(body))?,
        })
    }

    pub fn object_id(&self, domain: &[u8]) -> [u8; 48] {
        self.hash.object_digest(domain, &self.intent)
    }

    pub fn commit(self, account: &mut Account, height: u64, sequence: u64) {
        #[cfg(feature = "new-devnet-accounts")]
        crate::root_accounts::bind_recovered_account(account, &self.root_key, height);
        #[cfg(not(feature = "new-devnet-accounts"))]
        let _ = (&self.root_key, height);
        let auth = account
            .root_authority
            .as_mut()
            .expect("verified root deposit binds its source");
        auth.root_sequence = (sequence != auth.epoch).then_some(sequence);
    }
}

#[cfg(all(test, feature = "new-devnet-accounts"))]
mod tests {
    use super::*;

    #[test]
    fn retirement_changes_direct_deposit_authority_at_the_first_effective_height() {
        let hash = ChainHash::Sha384;
        let pair = signature::root_key_from_seeds(&[96; 96]);
        let source =
            RootAddress::derive(hash, pair.public_key.as_slice().try_into().unwrap()).to_string();
        let mut ledger = LedgerState::new(vec![]);
        ledger.everyday_key_owners = Some(Default::default());
        ledger.ensure_account(&source).balance = 10000;
        ledger.everyday_retirement_height = Some(10);
        let body = b"ordered deposit fixture";
        let message = deposit::signing_bytes(body, 0, false, 0);
        let sig = signature::sign(ROOT, &pair.private_key, deposit::CONTEXT, &message).unwrap();
        let encoded = deposit::DepositWitness {
            epoch: 0,
            root_key: &pair.public_key,
            everyday: None,
            root: &sig,
        }
        .encode();
        let verify = |state: &LedgerState, h, source_body: &[u8], fee| {
            VerifiedDeposit::verify(
                hash,
                state,
                &source,
                &pair.public_key,
                source_body,
                &encoded,
                h,
                1,
                Some(fee),
            )
        };
        assert!(verify(&ledger, 9, body, 500).is_none());
        assert!(verify(&ledger, 10, b"changed deposit", 500).is_none());
        assert!(verify(&ledger, 10, body, 1).is_none());
        let valid = verify(&ledger, 10, body, 500).unwrap();
        valid.commit(ledger.ensure_account(&source), 10, 1);
        assert!(verify(&ledger, 11, body, 500).is_none());
        let source = ledger.account(&source).unwrap();
        assert_eq!(source.sequence, 0);
        assert_eq!(source.root_authority.as_ref().unwrap().root_sequence(), 1);
    }
}
