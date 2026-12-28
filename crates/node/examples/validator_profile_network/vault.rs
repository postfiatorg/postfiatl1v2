//! Public observations for the loopback vault rehearsal.
use super::Result;
use postfiat_crypto_provider::bytes_to_hex;
use postfiat_rpc_sdk::root_accounts::EverydayBackup;
use postfiat_types::{
    vault_bridge_deposit_evidence_root, vault_bridge_deposit_id,
    vault_bridge_deposit_observation_root, vault_bridge_pftl_recipient_hash,
    vault_bridge_source_root_for_asset, vault_bridge_withdrawal_execution_observation_root,
    VaultBridgeDepositEvidence, VaultBridgeDepositObservation, VaultBridgeRedemption,
    VaultBridgeWithdrawalExecutionAttestation, VaultBridgeWithdrawalExecutionObservation,
};
use serde_json::{json, Value};
use std::fs;
use zeroize::Zeroizing;

pub(super) fn facts(arguments: &[String]) -> Result<Value> {
    let args: Vec<_> = arguments.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["deposit", recipient, nonce] => {
            let mut evidence = VaultBridgeDepositEvidence {
                source_chain_id: 42161,
                vault_address: format!("0x{}", "12".repeat(20)),
                token_address: format!("0x{}", "34".repeat(20)),
                depositor: format!("0x{}", "56".repeat(20)),
                pftl_recipient: (*recipient).into(),
                pftl_recipient_hash: vault_bridge_pftl_recipient_hash(recipient)?,
                amount_atoms: 10_000_099,
                nonce: nonce.repeat(32),
                route_binding: String::new(),
                deposit_id: String::new(),
                block_hash: "44".repeat(32),
                tx_hash: nonce.repeat(32),
                log_index: 7,
            };
            evidence.deposit_id = vault_bridge_deposit_id(&evidence)?;
            let observation = VaultBridgeDepositObservation::success_for_evidence(&evidence, 6);
            Ok(json!({
                "root": vault_bridge_deposit_evidence_root(&evidence)?,
                "domain": evidence.source_domain(), "asset": evidence.source_asset_ref(),
                "transaction": evidence.source_tx_or_attestation(), "finality": evidence.finality_ref(),
                "vault": evidence.vault_id(), "evidence": evidence, "observation": observation,
                "observation_root": vault_bridge_deposit_observation_root(&observation)?
            }))
        }
        ["buckets", path, asset] => {
            let buckets: Vec<postfiat_types::VaultBridgeBucketState> =
                serde_json::from_reader(fs::File::open(path)?)?;
            Ok(json!(vault_bridge_source_root_for_asset(&buckets, asset)?))
        }
        ["withdrawal", path, attestor, key] => {
            let redemption: VaultBridgeRedemption = serde_json::from_reader(fs::File::open(path)?)?;
            let backup: EverydayBackup = serde_json::from_slice(&Zeroizing::new(fs::read(key)?))?;
            let observation = VaultBridgeWithdrawalExecutionObservation::success_for_packet(
                &redemption.withdrawal_packet,
                redemption.withdrawal_packet_hash,
                "a7".repeat(32),
                "b8".repeat(32),
                4,
                6,
            );
            let attestation = VaultBridgeWithdrawalExecutionAttestation {
                observer_scheme: None,
                account_grant: None,
                attestor: (*attestor).into(),
                observation_root: vault_bridge_withdrawal_execution_observation_root(&observation)?,
                signature_hex: bytes_to_hex(&backup.sign(1, &observation.signing_bytes())?),
                observation,
            };
            Ok(serde_json::to_value(attestation)?)
        }
        _ => Err("expected deposit, buckets or withdrawal fixture arguments".into()),
    }
}
