//! Offline everyday approval and root signing of typed direct deposits.
use super::*;
use postfiat_types::{
    root_accounts::deposit as codec, FastLaneDepositV1, FastLanePrimaryOperationV1,
    FastLanePrimaryTransactionV1, FastSwapChainDomainV1, OwnedDepositV1, SignedFastLaneDepositV1,
    SignedOwnedDepositV1,
};

#[derive(Serialize, Deserialize)]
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
    let pair = key.restore()?;
    if epoch == 0 || input.parts().2 != pair.public_key {
        return Err("deposit source must match the everyday key");
    }
    let signature = signature::sign(
        pair.scheme,
        &pair.private_key,
        codec::CONTEXT,
        &codec::signing_bytes(&input.bytes()?, epoch, true, 0),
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
