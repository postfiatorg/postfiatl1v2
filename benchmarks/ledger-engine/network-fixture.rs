//! Build signed FastPay inputs for the disposable six-validator measurement.
use postfiat_crypto_provider::{
    bytes_to_hex, hex_to_bytes, ml_dsa_65_sign_with_context, ML_DSA_65_ALGORITHM,
};
use postfiat_node::{DevKeyFile, NodeOptions, ValidatorRegistry};
use postfiat_storage::NodeStore;
use postfiat_types::*;
use serde::{de::DeserializeOwned, Serialize};
use std::{env, error::Error, fs, path::Path};
type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    Ok(serde_json::from_slice(&fs::read(path)?)?)
}
fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    fs::write(path, serde_json::to_vec(value)?)?;
    Ok(())
}

fn main() -> Result<()> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [action, root, node] = args.as_slice() else {
        return Err("expected action, disposable root, node ID".into());
    };
    let root = Path::new(root);
    let dir = root.join(node);
    let store = NodeStore::try_new(&dir)?;
    let genesis = store.read_genesis()?;
    if genesis.chain_id != "ledger-engine-local-v1"
        || genesis.ledger_engine_activation_height != Some(1)
    {
        return Err("requires the disposable six-validator fixture".into());
    }
    postfiat_node::keyed_ledger::install_ledger_reader();
    let options = NodeOptions {
        data_dir: dir.clone(),
    };
    let height = store.read_chain_tip()?.height;
    match action.as_str() {
        "committee" => {
            let registry: ValidatorRegistry = read(&dir.join("validator_registry_genesis.json"))?;
            let start = height + 2;
            let committee = FastPayRecoveryCommitteeV1::from_public_keys(
                genesis.chain_id.clone(),
                postfiat_execution::genesis_hash(&genesis),
                genesis.protocol_version,
                1,
                start,
                100,
                registry
                    .validators
                    .into_iter()
                    .map(|v| (v.node_id, v.public_key_hex))
                    .collect(),
            )?;
            write(
                &root.join("fastpay-payload.json"),
                &FastPayRecoveryGovernancePayloadV1 {
                    committee,
                    policy: FastPayRecoveryPolicyV1 {
                        schema: FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
                        activation_height: start,
                        max_validity_blocks: 20,
                        max_recovery_blocks: 20,
                    },
                },
            )?;
        }
        "deposit" => {
            let key: DevKeyFile = read(&root.join("faucet.json"))?;
            let public = hex_to_bytes(&key.public_key_hex)?;
            let ledger = store.read_ledger()?;
            let deposit = OwnedDepositV1 {
                domain: FastSwapChainDomainV1 {
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: FastSwapOpaqueHashV1(
                        hex_to_bytes(&postfiat_execution::genesis_hash(&genesis))?
                            .try_into()
                            .map_err(|_| "genesis digest length")?,
                    ),
                    protocol_version: genesis.protocol_version,
                },
                source_address: key.address.clone(),
                source_pubkey: public.clone(),
                sequence: ledger
                    .account(&key.address)
                    .ok_or("missing faucet")?
                    .sequence
                    + 1,
                fee_pft: 2,
                destination_owner_pubkey: public,
                asset: "PFT".into(),
                amount_atoms: 100,
                valid_through_height: 80,
                nonce: [1; 32],
            };
            let signed = SignedOwnedDepositV1 {
                algorithm_id: ML_DSA_65_ALGORITHM.into(),
                signature: ml_dsa_65_sign_with_context(
                    &hex_to_bytes(&key.private_key_hex)?,
                    &deposit.signing_bytes().map_err(|e| format!("{e:?}"))?,
                    OWNED_DEPOSIT_CONTEXT_V1,
                )?,
                deposit,
            };
            postfiat_node::admit_fastlane_primary_to_mempool(
                &dir,
                FastLanePrimaryTransactionV1 {
                    operation: FastLanePrimaryOperationV1::OwnedDeposit { signed },
                },
            )?;
            postfiat_node::create_mempool_batch(postfiat_node::MempoolBatchOptions {
                data_dir: dir,
                batch_file: root.join(format!("batch-{}.json", height + 1)),
                max_transactions: 1,
            })?;
        }
        "order" => {
            let key: DevKeyFile = read(&root.join("faucet.json"))?;
            let ledger = store.read_ledger()?;
            let committee = ledger
                .fastpay_recovery_committees
                .last()
                .ok_or("missing FastPay committee")?;
            let object = ledger
                .owned_objects
                .iter()
                .find(|o| o.owner_pubkey_hex == key.public_key_hex && o.asset == "PFT")
                .ok_or("missing owned deposit")?;
            let mut order = OwnedTransferOrderV3 {
                domain: committee.certificate_domain(),
                recovery: FastPayOrderRecoveryV1 {
                    schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                    committee_epoch: committee.committee_epoch,
                    lock_id: "00".repeat(48),
                    valid_from_height: height,
                    expires_at_height: height + 5,
                    recovery_closes_at_height: height + 10,
                },
                inputs: vec![OwnedObjectRef {
                    id: object.id.clone(),
                    version: object.version,
                }],
                outputs: vec![OwnedOutputSpec {
                    owner_pubkey_hex: key.public_key_hex.clone(),
                    value: object.value - 1,
                    asset: "PFT".into(),
                }],
                fee: 1,
                nonce: height,
                memos: vec![],
            };
            order.recovery.lock_id = fastpay_transfer_lock_id_v1(&order);
            let signed = SignedOwnedTransferOrderV3 {
                owner_signature_hex: bytes_to_hex(&ml_dsa_65_sign_with_context(
                    &hex_to_bytes(&key.private_key_hex)?,
                    &postfiat_execution::owned_transfer_v3_signing_bytes(&order),
                    postfiat_execution::OWNED_TRANSFER_CONTEXT_V3,
                )?),
                owner_pubkey_hex: key.public_key_hex,
                order,
            };
            write(&root.join("order.json"), &signed)?;
        }
        "sign" => fs::write(
            root.join(format!("fastpay-vote-{node}.json")),
            postfiat_node::owned_sign_v3(
                options,
                &fs::read_to_string(root.join("order.json"))?,
                node,
            )?,
        )?,
        "apply" => fs::write(
            root.join(format!("fastpay-ack-{node}.json")),
            postfiat_node::owned_apply_v3(
                options,
                &fs::read_to_string(root.join("certificate.json"))?,
                node,
            )?,
        )?,
        _ => return Err("unrecognized fixture operation".into()),
    }
    Ok(())
}
