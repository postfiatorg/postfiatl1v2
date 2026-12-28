//! Offline holder authorizations for signed escrow, offer and NFT transactions.
use super::*;
use postfiat_types::{
    RootBusinessAuthorization, SignedEscrowTransaction, SignedNftTransaction,
    SignedOfferTransaction, UnsignedEscrowTransaction, UnsignedNftTransaction,
    UnsignedOfferTransaction,
};

pub enum Signer<'a> {
    Approve(&'a EverydayBackup, u64),
    Cosign(&'a RootBackup),
    Recover(&'a RootBackup, u64),
}

pub fn sign(
    family: &str,
    input: &[u8],
    signer: Signer<'_>,
) -> std::result::Result<Vec<u8>, String> {
    macro_rules! sign_typed {
        ($unsigned:ty, $signed:ident) => {{
            let mut tx: $unsigned = serde_json::from_slice(input).map_err(|e| e.to_string())?;
            let root = match signer {
                Signer::Approve(day, epoch) => {
                    if epoch == 0 || tx.root_business.is_some() {
                        return Err(
                            "expected an unsigned operation and an appointed everyday key".into(),
                        );
                    }
                    tx.everyday_intent = None;
                    tx.signature_algorithm_id = ROOT.algorithm_id().into();
                    let body = RootBusinessAuthorization::approval_bytes(
                        tx.business_signing_bytes(),
                        epoch,
                    );
                    let key = day.restore()?;
                    let witness = signature::sign(
                        key.scheme,
                        &key.private_key,
                        b"postfiat.account.business.approval.v1",
                        &body,
                    )
                    .map_err(|e| e.to_string())?;
                    tx.root_business = Some(RootBusinessAuthorization {
                        epoch,
                        everyday_approval: Some(bytes_to_hex(&witness)),
                    });
                    tx.validate()?;
                    return serde_json::to_vec(&tx).map_err(|e| e.to_string());
                }
                Signer::Cosign(root) => {
                    if tx
                        .root_business
                        .as_ref()
                        .is_none_or(|a| a.everyday_approval.is_none())
                    {
                        return Err("expected an everyday approval".into());
                    }
                    root
                }
                Signer::Recover(root, epoch) => {
                    if tx.root_business.is_some() {
                        return Err("expected an unsigned recovery operation".into());
                    }
                    tx.signature_algorithm_id = ROOT.algorithm_id().into();
                    tx.everyday_intent = None;
                    tx.root_business = Some(RootBusinessAuthorization {
                        epoch,
                        everyday_approval: None,
                    });
                    root
                }
            };
            tx.validate()?;
            if tx.source != root.address.to_string() {
                return Err("unexpected signing account".into());
            }
            let domain = Domain {
                chain_id: tx.chain_id.clone(),
                protocol_version: tx.protocol_version,
                chain_hash: root.chain_hash(),
                genesis: postfiat_crypto_provider::hex_to_bytes(&tx.genesis_hash)
                    .map_err(|e| e.to_string())?
                    .try_into()
                    .map_err(|_| "expected a genesis digest")?,
            };
            let key = root.restore(&domain)?;
            let signature = sign_hash_witness(
                &key.private_key,
                postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
                &tx.signing_bytes(),
            )
            .map_err(|e| e.to_string())?;
            serde_json::to_vec(&$signed {
                unsigned: tx,
                algorithm_id: ROOT.algorithm_id().into(),
                public_key_hex: bytes_to_hex(&key.public_key),
                signature_hex: bytes_to_hex(&signature),
            })
            .map_err(|e| e.to_string())
        }};
    }
    match family {
        "swap-leg-0" | "swap-leg-1" => sign_swap_leg(family == "swap-leg-1", input, signer),
        "fastlane-issuer-control"
        | "fast-asset-control"
        | "fastlane-exit"
        | "fastswap-leg-0"
        | "fastswap-leg-1" => sign_lane_instruction(family, input, signer),
        "escrow" => sign_typed!(UnsignedEscrowTransaction, SignedEscrowTransaction),
        "offer" => sign_typed!(UnsignedOfferTransaction, SignedOfferTransaction),
        "nft" => sign_typed!(UnsignedNftTransaction, SignedNftTransaction),
        _ => Err("expected escrow, offer or nft".into()),
    }
}

fn sign_swap_leg(
    second: bool,
    input: &[u8],
    signer: Signer<'_>,
) -> std::result::Result<Vec<u8>, String> {
    use postfiat_types::{
        AtomicSwapAuthorization, SwapRootAuthority, UnsignedAtomicSwapTransaction,
    };
    let (tx, approved): (UnsignedAtomicSwapTransaction, Option<String>) = match signer {
        Signer::Cosign(_) => {
            let (tx, witness): (_, String) =
                serde_json::from_slice(input).map_err(|e| e.to_string())?;
            (tx, Some(witness))
        }
        _ => (
            serde_json::from_slice(input).map_err(|e| e.to_string())?,
            None,
        ),
    };
    tx.validate()?;
    let leg = if second { &tx.leg_1 } else { &tx.leg_0 };
    let mode = leg
        .root_authority
        .ok_or("leg does not select root authority")?;
    let bytes = tx.signing_bytes();
    let root = match (signer, mode) {
        (Signer::Approve(day, expected), SwapRootAuthority::Dual { epoch })
            if expected == epoch && epoch > 0 =>
        {
            let approval = RootBusinessAuthorization::approval_bytes(bytes, epoch);
            let key = day.restore()?;
            let witness = signature::sign(
                key.scheme,
                &key.private_key,
                b"postfiat.account.business.approval.v1",
                &approval,
            )
            .map_err(|e| e.to_string())?;
            return serde_json::to_vec(&(tx, bytes_to_hex(&witness))).map_err(|e| e.to_string());
        }
        (Signer::Recover(root, expected), SwapRootAuthority::Recovery { epoch })
            if expected == epoch =>
        {
            root
        }
        (Signer::Cosign(root), SwapRootAuthority::Dual { .. }) => root,
        _ => return Err("signer does not match the mode and epoch in the swap intent".into()),
    };
    if leg.owner != root.address.to_string() {
        return Err("root does not own this swap leg".into());
    }
    let domain = Domain {
        chain_id: tx.chain_id.clone(),
        protocol_version: tx.protocol_version,
        chain_hash: root.chain_hash(),
        genesis: postfiat_crypto_provider::hex_to_bytes(&tx.genesis_hash)
            .map_err(|e| e.to_string())?
            .try_into()
            .map_err(|_| "expected a genesis digest")?,
    };
    let key = root.restore(&domain)?;
    let signature = sign_hash_witness(
        &key.private_key,
        postfiat_crypto_provider::TX_SIGNATURE_CONTEXT,
        &bytes,
    )
    .map_err(|e| e.to_string())?;
    serde_json::to_vec(&AtomicSwapAuthorization {
        everyday_approval: approved,
        owner: leg.owner.clone(),
        algorithm_id: ROOT.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&key.public_key),
        signature_hex: bytes_to_hex(&signature),
    })
    .map_err(|e| e.to_string())
}

/// Prepare an attestor's fixed withdrawal grant before the settlement payer signs.
pub fn sign_observation(
    domain: &Domain,
    input: &[u8],
    attestor: &str,
    expires: u64,
    signer: Signer<'_>,
) -> std::result::Result<Vec<u8>, String> {
    use postfiat_types::{VaultBridgeRedeemSettleOperation, WithdrawalObserverGrant};
    let mut settlement: VaultBridgeRedeemSettleOperation =
        serde_json::from_slice(input).map_err(|e| e.to_string())?;
    let slot = settlement
        .withdrawal_observations
        .iter()
        .position(|o| o.attestor == attestor)
        .ok_or("observer is missing")?;
    let observer = &mut settlement.withdrawal_observations[slot];
    let epoch = match signer {
        Signer::Approve(_, epoch) | Signer::Recover(_, epoch) => {
            if epoch == 0 || expires == 0 || observer.account_grant.is_some() {
                return Err("expected a new grant with positive epoch and expiry".into());
            }
            observer.account_grant = Some(WithdrawalObserverGrant {
                expires_at_height: expires,
                authority: RootBusinessAuthorization {
                    epoch,
                    everyday_approval: matches!(signer, Signer::Approve(..)).then(String::new),
                },
            });
            epoch
        }
        Signer::Cosign(_) => {
            let grant = observer
                .account_grant
                .as_ref()
                .ok_or("missing observer approval")?;
            if grant.expires_at_height != expires || grant.authority.everyday_approval.is_none() {
                return Err("observer expiry or mode mismatch".into());
            }
            grant.authority.epoch
        }
    };
    let unsigned = settlement.withdrawal_observations[slot]
        .grant_bytes(
            &domain.chain_id,
            &bytes_to_hex(&domain.genesis),
            domain.protocol_version,
            &settlement,
        )
        .expect("present grant");
    let observer = &mut settlement.withdrawal_observations[slot];
    match signer {
        Signer::Approve(day, _) => {
            let key = day.restore()?;
            let bytes = RootBusinessAuthorization::approval_bytes(unsigned, epoch);
            observer
                .account_grant
                .as_mut()
                .expect("present grant")
                .authority
                .everyday_approval = Some(bytes_to_hex(
                &signature::sign(
                    key.scheme,
                    &key.private_key,
                    b"postfiat.account.business.approval.v1",
                    &bytes,
                )
                .map_err(|e| e.to_string())?,
            ));
            observer.signature_hex.clear();
        }
        Signer::Cosign(root) | Signer::Recover(root, _) => {
            if root.address.to_string() != attestor {
                return Err("observer does not match the signing root".into());
            }
            let key = root.restore(domain)?;
            observer.signature_hex = bytes_to_hex(
                &sign_hash_witness(
                    &key.private_key,
                    b"postfiat.vault.withdrawal.observer.v1",
                    &unsigned,
                )
                .map_err(|e| e.to_string())?,
            );
            observer.validate()?;
        }
    }
    serde_json::to_vec(&settlement).map_err(|e| e.to_string())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct LaneApproval<T> {
    instruction: T,
    epoch: u64,
    signature_hex: String,
}

fn sign_lane_instruction(
    family: &str,
    input: &[u8],
    signer: Signer<'_>,
) -> std::result::Result<Vec<u8>, String> {
    use postfiat_types::{
        root_accounts::deposit as wire, FastAssetControlCommandV1, FastLaneExitIntentV1,
        SignedFastAssetControlCommandV1, SignedFastLaneExitIntentV1,
        FASTLANE_ASSET_CONTROL_CONTEXT_V1, FASTLANE_EXIT_CONTEXT_V1,
    };
    use postfiat_types::{
        FastSwapAuthorizationV1, FastSwapIntentV1, FastSwapOwnerAuthority as Mode,
        FASTSWAP_INTENT_CONTEXT_V1,
    };
    macro_rules! instruction {
        ($ty:ty, $ctx:expr, $terms:expr, $wrap:expr) => {{
            let (tx, epoch, approval): ($ty, _, _) = match signer {
                Signer::Cosign(_) => {
                    let pair: LaneApproval<$ty> =
                        serde_json::from_slice(input).map_err(|e| e.to_string())?;
                    (
                        pair.instruction,
                        pair.epoch,
                        Some(
                            postfiat_crypto_provider::hex_to_bytes(&pair.signature_hex)
                                .map_err(|e| e.to_string())?,
                        ),
                    )
                }
                Signer::Approve(_, epoch) | Signer::Recover(_, epoch) => (
                    serde_json::from_slice(input).map_err(|e| e.to_string())?,
                    epoch,
                    None,
                ),
            };
            if epoch == 0 {
                return Err("object instructions require a bound owner epoch".into());
            }
            let (chain, owner, public, mode, bytes) = $terms(&tx);
            if mode.is_some_and(|m: Mode| m.epoch() != epoch) {
                return Err("unexpected owner epoch".into());
            }
            let body = bytes.map_err(|e| format!("invalid lane instruction: {e:?}"))?;
            let (algorithm, proof) = match signer {
                Signer::Approve(key, _) => {
                    let pair = key.restore()?;
                    if pair.public_key != public {
                        return Err("instruction does not name the approving key".into());
                    }
                    match mode {
                        Some(Mode::Recovery { .. }) => return Err("root recovery required".into()),
                        Some(Mode::Everyday { .. }) => {
                            let context =
                                postfiat_types::root_accounts::everyday_lane_context($ctx, epoch);
                            (
                                pair.scheme,
                                signature::sign(pair.scheme, &pair.private_key, &context, &body)
                                    .map_err(|e| e.to_string())?,
                            )
                        }
                        _ => {
                            let sig = signature::sign(
                                pair.scheme,
                                &pair.private_key,
                                $ctx,
                                &wire::signing_bytes(&body, epoch, true, 0),
                            )
                            .map_err(|e| e.to_string())?;
                            return serde_json::to_vec(&LaneApproval {
                                instruction: tx,
                                epoch,
                                signature_hex: bytes_to_hex(&sig),
                            })
                            .map_err(|e| e.to_string());
                        }
                    }
                }
                Signer::Cosign(root) | Signer::Recover(root, _) => {
                    let dual = approval.is_some();
                    if mode.is_some_and(|m| {
                        !matches!(
                            (m, dual),
                            (Mode::Dual { .. }, true) | (Mode::Recovery { .. }, false)
                        )
                    }) {
                        return Err(
                            "signed authority mode does not match the selected operation".into(),
                        );
                    }
                    let key = root.restore(&Domain {
                        chain_hash: root.chain_hash(),
                        chain_id: chain.chain_id.clone(),
                        genesis: chain.genesis_hash.0,
                        protocol_version: chain.protocol_version,
                    })?;
                    if root.address.to_string() != owner {
                        return Err("lane instruction does not name the signing root".into());
                    }
                    if let Some(sig) = &approval {
                        let scheme = if sig.len() == EVERYDAY.signature_len() {
                            EVERYDAY
                        } else {
                            postfiat_types::root_accounts::SUCCESSOR
                        };
                        signature::verify(
                            scheme,
                            &public,
                            $ctx,
                            &wire::signing_bytes(&body, epoch, true, 0),
                            sig,
                        )
                        .map_err(|e| e.to_string())?;
                    } else if public != key.public_key {
                        return Err("recovery requires the root public key".into());
                    }
                    let sig = sign_hash_witness(
                        &key.private_key,
                        $ctx,
                        &wire::signing_bytes(&body, epoch, dual, u8::from(dual)),
                    )
                    .map_err(|e| e.to_string())?;
                    (
                        ROOT,
                        wire::DepositWitness {
                            epoch,
                            root_key: &key.public_key,
                            everyday: approval.as_deref(),
                            root: &sig,
                        }
                        .encode_object(),
                    )
                }
            };
            serde_json::to_vec(&$wrap(
                tx,
                algorithm.algorithm_id().to_owned(),
                public,
                proof,
            ))
            .map_err(|e| e.to_string())
        }};
    }
    match family {
        "fastlane-issuer-control" => instruction!(
            postfiat_types::FastLaneIssuerInstruction,
            postfiat_types::FASTLANE_ISSUER_INSTRUCTION_CONTEXT,
            |tx: &postfiat_types::FastLaneIssuerInstruction| (
                tx.committee.chain.clone(),
                tx.issuer.clone(),
                tx.public_key.clone(),
                Some(tx.authority),
                tx.signing_bytes()
            ),
            |instruction, algorithm_id, _, signature| {
                postfiat_types::SignedFastLaneIssuerInstruction {
                    instruction,
                    algorithm_id,
                    signature,
                }
            }
        ),
        "fast-asset-control" => instruction!(
            FastAssetControlCommandV1,
            FASTLANE_ASSET_CONTROL_CONTEXT_V1,
            |tx: &FastAssetControlCommandV1| (
                tx.domain.chain.clone(),
                tx.issuer_address.clone(),
                tx.issuer_control_pubkey.clone(),
                None,
                tx.canonical_bytes()
            ),
            |command, algorithm_id, _, signature| SignedFastAssetControlCommandV1 {
                command,
                algorithm_id,
                signature
            }
        ),
        "fastlane-exit" => instruction!(
            FastLaneExitIntentV1,
            FASTLANE_EXIT_CONTEXT_V1,
            |tx: &FastLaneExitIntentV1| (
                tx.committee.chain.clone(),
                tx.owner_address.clone(),
                tx.owner_pubkey.clone(),
                None,
                tx.canonical_bytes()
            ),
            |intent, algorithm_id, _, signature| SignedFastLaneExitIntentV1 {
                intent,
                algorithm_id,
                signature
            }
        ),
        "fastswap-leg-0" | "fastswap-leg-1" => {
            let role = u8::from(family == "fastswap-leg-1");
            instruction!(
                FastSwapIntentV1,
                FASTSWAP_INTENT_CONTEXT_V1,
                |tx: &FastSwapIntentV1| {
                    let party = if role == 0 { &tx.party_0 } else { &tx.party_1 };
                    let mode = tx.owner_authorities.map(|roles| roles[usize::from(role)]);
                    let bytes = mode
                        .ok_or(postfiat_types::FastSwapCodecError::NonCanonical(
                            "owner authorities",
                        ))
                        .and_then(|_| tx.owner_signing_bytes(role));
                    (
                        tx.domain.chain.clone(),
                        party.owner_address.clone(),
                        party.owner_pubkey.clone(),
                        mode,
                        bytes,
                    )
                },
                |_, algorithm_id, public_key, signature| FastSwapAuthorizationV1 {
                    role,
                    algorithm_id,
                    public_key,
                    signature
                }
            )
        }
        _ => Err("unknown lane instruction".into()),
    }
}
