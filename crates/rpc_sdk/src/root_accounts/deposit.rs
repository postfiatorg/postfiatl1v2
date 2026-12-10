//! Offline everyday approval and root signing of typed direct deposits.
use super::*;
use postfiat_types::{
    root_accounts::deposit as codec, FastLaneDepositV1, FastLanePrimaryOperationV1,
    FastLanePrimaryTransactionV1, FastSwapChainDomainV1, OwnedDepositV1, SignedFastLaneDepositV1,
    SignedOwnedDepositV1,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Input {
    Owned(OwnedDepositV1),
    Lane(FastLaneDepositV1),
}

impl Input {
    fn parts(&self) -> (&FastSwapChainDomainV1, &str, &[u8]) {
        match self {
            Self::Owned(d) => (&d.domain, &d.source_address, &d.source_pubkey),
            Self::Lane(d) => (&d.domain, &d.source_address, &d.source_pubkey),
        }
    }

    fn for_root(mut self, epoch: u64, hash: Option<ChainHash>) -> Result<Self> {
        let intent = match &mut self {
            Self::Owned(deposit) => deposit.everyday_intent.take(),
            Self::Lane(deposit) => deposit.everyday_intent.take(),
        };
        if intent.is_some_and(|intent| {
            intent.epoch != epoch || hash.is_some_and(|hash| hash != intent.chain_hash)
        }) {
            return Err("prepared deposit differs from the signing domain");
        }
        // The root witness signs its own epoch and the root account binds the chain hash.
        Ok(self)
    }

    fn bytes(&self) -> Result<Vec<u8>> {
        match self {
            Self::Owned(d) => d.signing_bytes(),
            Self::Lane(d) => d.signing_bytes(),
        }
        .map_err(|_| "invalid deposit")
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    pub input: Input,
    pub epoch: u64,
    pub signature: Vec<u8>,
}

pub fn approve(key: &EverydayBackup, epoch: u64, input: Input) -> Result<Approval> {
    if matches!(input, Input::Owned(_)) {
        return Err(
            "FastPay owned deposits use everyday signing and `wrap-cosign` / `cosign_owned_deposit`, not `approve-deposit`",
        );
    }
    let pair = key.restore()?;
    if epoch == 0 || input.parts().2 != pair.public_key {
        return Err("deposit source must match the everyday key");
    }
    let signature = signature::sign(
        pair.scheme,
        &pair.private_key,
        codec::CONTEXT,
        &codec::signing_bytes(
            &input.clone().for_root(epoch, None)?.bytes()?,
            epoch,
            true,
            0,
        ),
    )
    .map_err(|_| "cannot sign deposit approval")?;
    Ok(Approval {
        input,
        epoch,
        signature,
    })
}

pub fn sign(
    key: &RootBackup,
    hash: ChainHash,
    epoch: u64,
    input: Input,
    approval: Option<&[u8]>,
) -> Result<FastLanePrimaryTransactionV1> {
    if matches!(input, Input::Owned(_)) {
        return Err(
            "FastPay owned deposits use everyday signing and `wrap-cosign` / `cosign_owned_deposit`, not `cosign-deposit`/`recover-deposit`",
        );
    }
    let input = input.for_root(epoch, Some(hash))?;
    let (chain, owner, primary) = input.parts();
    let d = Domain {
        chain_id: chain.chain_id.clone(),
        genesis: chain.genesis_hash.0,
        chain_hash: hash,
        protocol_version: chain.protocol_version,
    };
    let pair = key.restore(&d)?;
    if owner != key.address.to_string() {
        return Err("deposit source must match the root address");
    }
    let bytes = input.bytes()?;
    if let Some(day) = approval {
        signature::verify(
            if day.len() == EVERYDAY.signature_len() {
                EVERYDAY
            } else {
                postfiat_types::root_accounts::SUCCESSOR
            },
            primary,
            codec::CONTEXT,
            &codec::signing_bytes(&bytes, epoch, true, 0),
            day,
        )
        .map_err(|_| "invalid everyday approval")?;
    } else if primary != pair.public_key {
        return Err("deposit recovery requires the root public key");
    }
    eprintln!(
        "chain {} genesis {} epoch {} deposit {}",
        d.chain_id,
        bytes_to_hex(&d.genesis),
        epoch,
        serde_json::to_string(&input).map_err(|_| "invalid deposit")?
    );
    let dual = approval.is_some();
    let root = sign_hash_witness(
        &pair.private_key,
        codec::CONTEXT,
        &codec::signing_bytes(&bytes, epoch, dual, u8::from(dual)),
    )
    .map_err(|_| "cannot sign root deposit")?;
    let signature = codec::DepositWitness {
        epoch,
        root_key: &pair.public_key,
        everyday: approval,
        root: &root,
    }
    .encode();
    let algorithm_id = ROOT.algorithm_id().to_owned();
    Ok(FastLanePrimaryTransactionV1 {
        operation: match input {
            Input::Owned(deposit) => FastLanePrimaryOperationV1::OwnedDeposit {
                signed: SignedOwnedDepositV1 {
                    deposit,
                    algorithm_id,
                    signature,
                },
            },
            Input::Lane(deposit) => FastLanePrimaryOperationV1::Deposit {
                signed: SignedFastLaneDepositV1 {
                    deposit,
                    algorithm_id,
                    signature,
                },
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use postfiat_types::{
        root_accounts::EverydayIntent, FastAssetIdV1, FastAssetRuleHashV1, FastSwapOpaqueHashV1,
    };

    #[test]
    fn prepared_deposit_can_be_cosigned_after_key_replacement() {
        let domain = Domain {
            chain_id: "wallet-deposit".into(),
            genesis: [9; 48],
            protocol_version: 1,
            chain_hash: ChainHash::Sha384,
        };
        let root = RootBackup::generate(&domain).unwrap();
        let day = EverydayBackup::generate().unwrap();
        let public = day.restore().unwrap().public_key;
        let chain = FastSwapChainDomainV1 {
            chain_id: domain.chain_id.clone(),
            genesis_hash: FastSwapOpaqueHashV1(domain.genesis),
            protocol_version: 1,
        };
        let owned = OwnedDepositV1 {
            everyday_intent: Some(EverydayIntent {
                chain_hash: domain.chain_hash,
                epoch: 6,
            }),
            domain: chain.clone(),
            source_address: root.address.to_string(),
            source_pubkey: public.clone(),
            sequence: 9,
            fee_pft: 500,
            destination_owner_pubkey: public.clone(),
            asset: "PFT".into(),
            amount_atoms: 200,
            valid_through_height: 50,
            nonce: [4; 32],
        };
        // FastPay OwnedDeposit must use everyday signing + wrap-cosign / cosign_owned_deposit.
        let owned_approve_err = approve(&day, 6, Input::Owned(owned.clone()))
            .err()
            .expect("OwnedDeposit must be rejected by approve-deposit");
        assert!(owned_approve_err.contains("wrap-cosign"));
        let owned_sign_err = sign(&root, domain.chain_hash, 6, Input::Owned(owned), None)
            .err()
            .expect("OwnedDeposit must be rejected by cosign-deposit/recover-deposit");
        assert!(owned_sign_err.contains("wrap-cosign"));

        // FastSwap bridge Deposit continues to use DepositWitness through approve + sign.
        let lane = FastLaneDepositV1 {
            everyday_intent: Some(EverydayIntent {
                chain_hash: domain.chain_hash,
                epoch: 6,
            }),
            domain: chain,
            source_address: root.address.to_string(),
            source_pubkey: public.clone(),
            sequence: 9,
            fee_pft: 500,
            destination_owner_pubkey: public,
            destination_holder_permit_id: None,
            asset_id: FastAssetIdV1::native_pft(),
            asset_rule_hash: FastAssetRuleHashV1([0; 48]),
            amount_atoms: 200,
            nonce: [4; 32],
        };
        assert!(approve(&day, 5, Input::Lane(lane.clone())).is_err());
        let approval = approve(&day, 6, Input::Lane(lane.clone())).unwrap();
        assert!(sign(
            &root,
            ChainHash::Sha3_384,
            6,
            approval.input.clone(),
            Some(&approval.signature)
        )
        .is_err());
        let dual = sign(
            &root,
            domain.chain_hash,
            6,
            approval.input,
            Some(&approval.signature),
        )
        .unwrap();
        let FastLanePrimaryOperationV1::Deposit { signed } = dual.operation else {
            panic!("expected fastlane deposit")
        };
        let mut expected = lane;
        expected.everyday_intent = None;
        assert_eq!(signed.deposit, expected);
        assert_eq!(
            codec::DepositWitness::decode(&signed.signature)
                .unwrap()
                .epoch,
            6
        );
    }
}
