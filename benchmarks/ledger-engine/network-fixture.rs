//! Build signed transaction inputs for the disposable six-validator measurement.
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
    if !matches!(
        genesis.chain_id.as_str(),
        "ledger-engine-local-v1" | "ledger-engine-growth-1"
    ) || genesis.validator_count != 6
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
        "payment" | "nft" => {
            let signer: String = read(&root.join("fixture-signer.json"))?;
            let key: DevKeyFile = read(&root.join(match signer.as_str() {
                "holder" => "holder.json",
                "faucet" => "faucet.json",
                _ => return Err("unrecognized fixture wallet".into()),
            }))?;
            let ledger = store.read_ledger()?;
            let sequence = ledger
                .account(&key.address)
                .ok_or("missing signing account")?
                .sequence
                + 1;
            let secret = hex_to_bytes(&key.private_key_hex)?;
            let sign = |bytes: &[u8]| {
                postfiat_crypto_provider::ml_dsa_65_sign(&secret, bytes).map(|s| bytes_to_hex(&s))
            };
            let hash = postfiat_execution::genesis_hash(&genesis);
            let signed = if action == "payment" {
                let unsigned = UnsignedPaymentV2 {
                    everyday_intent: None,
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: hash,
                    protocol_version: genesis.protocol_version,
                    address_namespace: ADDRESS_NAMESPACE.into(),
                    transaction_kind: PAYMENT_V2_TRANSACTION_KIND.into(),
                    signature_algorithm_id: ML_DSA_65_ALGORITHM.into(),
                    from: key.address,
                    to: format!("pf{}", "a".repeat(40)),
                    amount: 100,
                    fee: 100,
                    sequence,
                    memos: vec![PaymentMemo {
                        memo_type: "01".into(),
                        memo_format: String::new(),
                        memo_data: "42".into(),
                    }],
                };
                serde_json::to_value(SignedPaymentV2 {
                    signature_hex: sign(&unsigned.signing_bytes())?,
                    unsigned,
                    algorithm_id: ML_DSA_65_ALGORITHM.into(),
                    public_key_hex: key.public_key_hex,
                })?
            } else {
                let operation: NftTransactionOperation = read(&root.join("operation.json"))?;
                let unsigned = UnsignedNftTransaction {
                    everyday_intent: None,
                    root_business: None,
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: hash,
                    protocol_version: genesis.protocol_version,
                    address_namespace: ADDRESS_NAMESPACE.into(),
                    transaction_kind: operation.transaction_kind().into(),
                    signature_algorithm_id: ML_DSA_65_ALGORITHM.into(),
                    source: key.address,
                    fee: 100,
                    sequence,
                    operation,
                };
                serde_json::to_value(SignedNftTransaction {
                    signature_hex: sign(&unsigned.signing_bytes())?,
                    unsigned,
                    algorithm_id: ML_DSA_65_ALGORITHM.into(),
                    public_key_hex: key.public_key_hex,
                })?
            };
            write(&root.join("wallet-signed.json"), &signed)?;
        }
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
                        retired_schemes: Default::default(),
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
                everyday_intent: None,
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
        "heartbeat" => {
            let batch = postfiat_mempool_dag::build_heartbeat_batch(
                &postfiat_mempool_dag::MempoolBatchDomain {
                    root_accounts: genesis.root_account_hash.is_some(),
                    account_verification_units: None,
                    fastpay_compact_filings: false,
                    chain_id: genesis.chain_id.clone(),
                    genesis_hash: postfiat_execution::genesis_hash(&genesis),
                    protocol_version: genesis.protocol_version,
                },
                height + 1,
            )?;
            write(
                &root.join(format!("batch-{}.json", height + 1)),
                &batch.batch,
            )?;
        }
        "order" | "unwrap-order" => {
            let key: DevKeyFile = read(&root.join("faucet.json"))?;
            let ledger = store.read_ledger()?;
            let committee = ledger
                .fastpay_recovery_committees
                .last()
                .ok_or("missing FastPay committee")?;
            let object = ledger
                .owned_objects
                .iter()
                .filter(|o| o.owner_pubkey_hex == key.public_key_hex && o.asset == "PFT")
                .max_by_key(|o| o.value)
                .ok_or("missing owned deposit")?;
            let domain = committee.certificate_domain();
            let recovery = FastPayOrderRecoveryV1 {
                owner_key_epoch: None,
                schema: FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                committee_epoch: committee.committee_epoch,
                lock_id: "00".repeat(48),
                valid_from_height: height,
                expires_at_height: height + 5,
                recovery_closes_at_height: height + 10,
            };
            let inputs = vec![OwnedObjectRef {
                id: object.id.clone(),
                version: object.version,
            }];
            if action == "unwrap-order" {
                let mut order = OwnedUnwrapOrderV3 {
                    domain,
                    recovery,
                    inputs,
                    to_address: key.address.clone(),
                    amount: object.value - 1,
                    asset: "PFT".into(),
                    fee: 1,
                    nonce: height,
                    memos: vec![],
                };
                order.recovery.lock_id = fastpay_unwrap_lock_id_v1(&order);
                let signature = ml_dsa_65_sign_with_context(
                    &hex_to_bytes(&key.private_key_hex)?,
                    &postfiat_execution::owned_unwrap_v3_signing_bytes(&order),
                    postfiat_execution::OWNED_UNWRAP_CONTEXT_V3,
                )?;
                return write(
                    &root.join("order.json"),
                    &SignedOwnedUnwrapOrderV3 {
                        order,
                        owner_pubkey_hex: key.public_key_hex,
                        owner_signature_hex: bytes_to_hex(&signature),
                    },
                );
            }
            let mut order = OwnedTransferOrderV3 {
                domain,
                recovery,
                inputs,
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
        "sign" | "unwrap-sign" => fs::write(
            root.join(format!("fastpay-vote-{node}.json")),
            (if action == "unwrap-sign" {
                postfiat_node::owned_unwrap_sign_v3
            } else {
                postfiat_node::owned_sign_v3
            })(options, &fs::read_to_string(root.join("order.json"))?, node)?,
        )?,
        "apply" | "unwrap-apply" => fs::write(
            root.join(format!("fastpay-ack-{node}.json")),
            (if action == "unwrap-apply" {
                postfiat_node::owned_unwrap_apply_v3
            } else {
                postfiat_node::owned_apply_v3
            })(
                options,
                &fs::read_to_string(root.join("certificate.json"))?,
                node,
            )?,
        )?,
        _ => return Err("unrecognized fixture operation".into()),
    }
    Ok(())
}
