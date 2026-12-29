use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PfUsdcEgressWitnessOptions {
    pub data_dir: PathBuf,
    pub withdrawal_id: String,
    pub prior_checkpoint_block_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PfUsdcCheckpointWitnessOptions {
    pub data_dir: PathBuf,
    pub prior_checkpoint_block_id: String,
    pub target_block_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PftlUniswapReceiptWitnessOptions {
    pub data_dir: PathBuf,
    /// Needed only when more than one route holds an export with this hash.
    pub route_id: Option<String>,
    pub packet_hash: String,
    pub prior_checkpoint_block_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PftlUniswapExportProofInputOptions {
    pub data_dir: PathBuf,
    /// Needed only when more than one route holds an export with this hash.
    pub route_id: Option<String>,
    pub packet_hash: String,
    pub prior_checkpoint_block_id: String,
    /// The route's base configuration digest, before the multipliers. The chain
    /// stores only the digest that wraps it.
    pub base_route_config_digest: String,
}

pub(super) struct ExportedFinalitySegment {
    pub(super) prior_checkpoint_block_id: String,
    pub(super) finality_ancestry: Vec<PfUsdcEgressFinalityStepV1>,
    pub(super) committee_epoch: u64,
    pub(super) committee: Vec<ValidatorRegistryEntry>,
}

pub fn pfusdc_egress_witness(
    options: PfUsdcEgressWitnessOptions,
) -> io::Result<PfUsdcEgressProofWitnessV1> {
    validate_lower_hex_len("withdrawal_id", &options.withdrawal_id, 96)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if let Some(prior) = options.prior_checkpoint_block_id.as_deref() {
        validate_lower_hex_len("prior_checkpoint_block_id", prior, 96)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    }
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let receipts = store.read_receipts()?;
    let blocks = store.read_blocks()?;

    let redemption = ledger
        .vault_bridge_redemptions
        .iter()
        .find(|redemption| redemption.withdrawal_packet.withdrawal_id == options.withdrawal_id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "withdrawal ID is not finalized"))?;
    let block = blocks
        .blocks
        .iter()
        .find(|block| block.header.height == redemption.created_at_height)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "withdrawal block is unavailable")
        })?;
    let expected_root = block.header.bridge_exit_root.as_deref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "withdrawal block predates the Tier-4 bridge-exit-root encoding",
        )
    })?;
    let activation_height =
        bridge_exit_root_activation_height_for_chain(&governance).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "bridge exit root is not governed",
            )
        })?;
    if block.header.height < activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "withdrawal block is before bridge-exit-root activation",
        ));
    }
    let block_receipts = receipts_for_block(&receipts, &block.receipt_ids)?;
    let receipt = block_receipts
        .iter()
        .find(|receipt| receipt.tx_id == redemption.withdrawal_packet.burn_tx_id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "burn receipt is absent"))?;
    if !receipt.accepted || receipt.code != BRIDGE_EXIT_ACCEPTED_RECEIPT_CODE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "burn receipt is not literal accepted",
        ));
    }

    let leaves =
        bridge_exit_leaves_for_block(&governance, &ledger, &block_receipts, block.header.height)?;
    let leaf_index = leaves
        .iter()
        .position(|leaf| leaf.withdrawal_id == options.withdrawal_id)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "withdrawal exit leaf is absent")
        })?;
    let rejections =
        super::batch_snapshot::bridge_rejection_leaves_for_block(&ledger, block.header.height)?;
    let hashes = super::batch_snapshot::bridge_settlement_commitments(
        &leaves,
        &rejections,
        &ledger.solana_exclusions_at(block.header.height),
    )
    .map_err(io::Error::other)?;
    let merkle_proof =
        postfiat_types::bridge_settlement_proof_v1(&hashes, leaf_index, leaves[leaf_index].clone())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    postfiat_types::verify_bridge_exit_merkle_proof_v1(expected_root, &merkle_proof)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

    let bucket = ledger
        .vault_bridge_bucket(&redemption.bucket_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "withdrawal bucket is absent"))?;
    let route_profile = if redemption.withdrawal_packet.source_chain_id
        == postfiat_types::SOLANA_EGRESS_PACKET_CHAIN
        && postfiat_types::solana_exit::custody(&genesis.chain_id).matches(
            bucket,
            postfiat_types::solana_exit::second_release_active(
                &genesis.chain_id,
                &genesis_hash(&genesis),
                block.header.height,
            ),
        )
        && postfiat_types::solana_exit::release_height(&genesis.chain_id, &genesis_hash(&genesis))
            .is_some_and(|h| h <= block.header.height)
    {
        postfiat_types::solana_exit::active(&governance, block.header.height)
            .map(|(r, _)| r.clone())
    } else {
        governance
            .authorized_vault_bridge_route_profile(&redemption.asset_id, &bucket.policy_hash)
            .cloned()
    }
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let commit = block.header.consensus_v2_commit.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Tier-4 egress witness requires a consensus-v2 commit",
        )
    })?;
    if commit.proposal.block.bridge_exit_root.as_deref() != Some(expected_root) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "consensus-v2 commit does not bind the block bridge-exit root",
        ));
    }
    let prior_checkpoint_block_id = options
        .prior_checkpoint_block_id
        .unwrap_or_else(|| block.header.parent_hash.clone());
    let segment = pfusdc_export_finality_segment(
        &store,
        &genesis,
        &governance,
        &blocks,
        prior_checkpoint_block_id,
        &block,
    )?;
    let witness = PfUsdcEgressProofWitnessV1 {
        schema: PFUSDC_EGRESS_PROOF_WITNESS_SCHEMA_V1.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        genesis: genesis.clone(),
        protocol_version: genesis.protocol_version,
        bridge_exit_root_activation_height: activation_height,
        prior_checkpoint_block_id: segment.prior_checkpoint_block_id,
        finality_ancestry: segment.finality_ancestry,
        route_profile,
        block,
        receipt,
        merkle_proof,
        withdrawal_packet: redemption.withdrawal_packet,
        withdrawal_packet_hash: redemption.withdrawal_packet_hash,
        withdrawal_packet_evm_digest: redemption.withdrawal_packet_evm_digest,
        committee_epoch: segment.committee_epoch,
        committee: segment.committee,
    };
    witness
        .validate_bounds()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(witness)
}

pub fn pfusdc_refund_witness(
    options: PfUsdcCheckpointWitnessOptions,
    deposit_id: &str,
) -> io::Result<postfiat_types::ArcRefundWitnessV1> {
    let store = NodeStore::new(options.data_dir.clone());
    let checkpoint = pfusdc_checkpoint_witness(options)?;
    let ledger = store.read_ledger()?;
    let height = checkpoint.block.header.height;
    let receipts = receipts_for_block(&store.read_receipts()?, &checkpoint.block.receipt_ids)?;
    let exits =
        bridge_exit_leaves_for_block(&store.read_governance()?, &ledger, &receipts, height)?;
    let rejections = super::batch_snapshot::bridge_rejection_leaves_for_block(&ledger, height)?;
    let index = rejections
        .iter()
        .position(|leaf| leaf.deposit_id == deposit_id)
        .ok_or_else(|| io::Error::other("deposit not cancelled in target block"))?;
    let hashes = super::batch_snapshot::bridge_settlement_commitments(
        &exits,
        &rejections,
        &ledger.solana_exclusions_at(height),
    )
    .map_err(io::Error::other)?;
    let rejection = postfiat_types::bridge_settlement_proof_v1(
        &hashes,
        exits.len() + index,
        rejections[index].clone(),
    )
    .map_err(io::Error::other)?;
    let root = checkpoint
        .block
        .header
        .bridge_exit_root
        .as_deref()
        .ok_or_else(|| io::Error::other("missing bridge exit root"))?;
    postfiat_types::verify_bridge_rejection_proof_v1(root, &rejection).map_err(io::Error::other)?;
    Ok(postfiat_types::ArcRefundWitnessV1 {
        checkpoint,
        rejection,
    })
}

pub fn solana_refund_witness(
    options: PfUsdcCheckpointWitnessOptions,
    deposit_id: &str,
) -> io::Result<postfiat_types::SolanaRefundWitness> {
    let store = NodeStore::new(options.data_dir.clone());
    let checkpoint = pfusdc_checkpoint_witness(options)?;
    let ledger = store.read_ledger()?;
    let height = checkpoint.block.header.height;
    let receipts = receipts_for_block(&store.read_receipts()?, &checkpoint.block.receipt_ids)?;
    let exits =
        bridge_exit_leaves_for_block(&store.read_governance()?, &ledger, &receipts, height)?;
    let rejections = super::batch_snapshot::bridge_rejection_leaves_for_block(&ledger, height)?;
    let exclusions = ledger.solana_exclusions_at(height);
    let index = exclusions
        .iter()
        .position(|leaf| leaf.deposit_id == deposit_id)
        .ok_or_else(|| io::Error::other("deposit not excluded in target block"))?;
    let hashes =
        super::batch_snapshot::bridge_settlement_commitments(&exits, &rejections, &exclusions)
            .map_err(io::Error::other)?;
    let exclusion = postfiat_types::bridge_settlement_proof_v1(
        &hashes,
        exits.len() + rejections.len() + index,
        exclusions[index].clone(),
    )
    .map_err(io::Error::other)?;
    let root = checkpoint
        .block
        .header
        .bridge_exit_root
        .as_deref()
        .ok_or_else(|| io::Error::other("missing bridge exit root"))?;
    exclusions[index]
        .verify_refund(height, root, &exclusion)
        .map_err(io::Error::other)?;
    Ok(postfiat_types::SolanaRefundWitness {
        checkpoint,
        exclusion,
    })
}

pub fn pfusdc_checkpoint_witness(
    options: PfUsdcCheckpointWitnessOptions,
) -> io::Result<PfUsdcCheckpointProofWitnessV1> {
    validate_lower_hex_len(
        "prior_checkpoint_block_id",
        &options.prior_checkpoint_block_id,
        96,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    validate_lower_hex_len("target_block_id", &options.target_block_id, 96)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let blocks = store.read_blocks()?;
    let block = blocks
        .blocks
        .iter()
        .find(|candidate| candidate.header.block_hash == options.target_block_id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "target block is unavailable"))?;
    let segment = pfusdc_export_finality_segment(
        &store,
        &genesis,
        &governance,
        &blocks,
        options.prior_checkpoint_block_id,
        &block,
    )?;
    let witness = PfUsdcCheckpointProofWitnessV1 {
        schema: PFUSDC_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        genesis: genesis.clone(),
        protocol_version: genesis.protocol_version,
        prior_checkpoint_block_id: segment.prior_checkpoint_block_id,
        finality_ancestry: segment.finality_ancestry,
        block,
        committee_epoch: segment.committee_epoch,
        committee: segment.committee,
    };
    witness
        .validate_bounds()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(witness)
}

/// The V1 export guest's witness of one finalized export, checked with the
/// guest's own statement before it is returned.
pub fn pftl_uniswap_receipt_witness(
    options: PftlUniswapReceiptWitnessOptions,
) -> io::Result<PftlUniswapReceiptProofWitnessV1> {
    let witness = build_pftl_uniswap_receipt_witness(options)?;
    verify_pftl_uniswap_receipt_witness_v1(&witness)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(witness)
}

/// The V2 export guest's input for one finalized export, checked with the
/// guest's own statement before it is returned. Beside the V1 witness it holds
/// the archived text of the export's block and of every interior block, and the
/// route's base configuration digest.
pub fn pftl_uniswap_export_proof_input(
    options: PftlUniswapExportProofInputOptions,
) -> io::Result<postfiat_pftl_uniswap_proofs::v2::ExportProofInput> {
    validate_lower_hex_len(
        "base_route_config_digest",
        &options.base_route_config_digest,
        96,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let mut witness = build_pftl_uniswap_receipt_witness(PftlUniswapReceiptWitnessOptions {
        data_dir: options.data_dir.clone(),
        route_id: options.route_id,
        packet_hash: options.packet_hash,
        prior_checkpoint_block_id: options.prior_checkpoint_block_id,
    })?;
    let archive = NodeStore::new(options.data_dir).read_batch_archive()?;
    let target_payload_json =
        fill_archived_payloads(&archive, &mut witness.finality_ancestry, &witness.block)?;
    let input = postfiat_pftl_uniswap_proofs::v2::ExportProofInput::Receipt {
        target_payload_json,
        witness: Box::new(witness),
        base_route_config_digest: options.base_route_config_digest,
    };
    input
        .verify()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(input)
}

/// Puts every interior block's archived text in its step and returns the
/// target block's. The V2 guest opens each signed payload hash against it.
fn fill_archived_payloads(
    archive: &BatchArchive,
    steps: &mut [PfUsdcEgressFinalityStepV1],
    target: &BlockRecord,
) -> io::Result<String> {
    let archived = |candidate: &BlockRecord| -> io::Result<String> {
        archive
            .find(&candidate.header.batch_kind, &candidate.header.batch_id)
            .map(|entry| entry.payload_json.clone())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "block {} batch payload is not archived",
                        candidate.header.height
                    ),
                )
            })
    };
    for step in steps {
        step.governance_payload_json = archived(&step.block)?;
    }
    archived(target)
}

/// The route as `receipt`'s export left it. The stored route is that only until
/// it changes again: another order, export or redemption, a new price epoch, a
/// pause. After that, the archive is replayed and the export's block is executed
/// up to the export. Either way the result must hash to the receipt.
fn pftl_uniswap_route_at_export(
    store: &NodeStore,
    genesis: &Genesis,
    blocks: &BlockLog,
    stored: PftlUniswapConsensusRouteState,
    receipt: &PftlUniswapConsensusReceipt,
) -> io::Result<PftlUniswapConsensusRouteState> {
    if pftl_uniswap_route_state_hash(&stored) == receipt.state_after_hash {
        return Ok(stored);
    }
    // `Some(None)`: the replay reached the export's block and no attempt matched.
    let mut at_export = None;
    let replayed = crate::block_replay_wallet::verify_replayed_blocks_before_payload(
        store,
        genesis,
        blocks,
        &store.read_batch_archive()?,
        &store.read_receipts()?,
        crate::block_replay_wallet::RegistryReplayPolicy::Historical,
        &mut |block, archived, governance, ledger, shielded| {
            if block.header.height != receipt.block_height {
                return Ok(());
            }
            let batch: TransactionBatch = parse_archived_payload(block, archived)?;
            let mut matching = None;
            for (last, transaction) in batch.asset_transactions.iter().enumerate() {
                // A rejected attempt stays in the block and can name the same
                // packet. The export is the one whose route hashes to the receipt.
                if !matches!(
                    &transaction.unsigned.operation,
                    AssetTransactionOperation::PftlUniswapExportDebit(operation)
                        if operation.route_id == receipt.route_id
                            && Some(&operation.packet_hash) == receipt.packet_hash.as_ref()
                ) {
                    continue;
                }
                let through = crate::execution_actions::transparent_batch_through(
                    genesis, ledger, &batch, last,
                );
                let mut ledger = ledger.clone();
                crate::execution_actions::execute_transparent_batch_with_limits(
                    genesis,
                    governance,
                    &mut ledger,
                    &through,
                    block.header.height,
                    asset_execution_compatibility_for_genesis_and_governance(genesis, governance),
                    shielded,
                    &block.fastpay_pre_state_effects,
                )?;
                matching = ledger
                    .pftl_uniswap_route(&receipt.route_id)
                    .filter(|route| {
                        pftl_uniswap_route_state_hash(route) == receipt.state_after_hash
                    })
                    .cloned();
                if matching.is_some() {
                    break;
                }
            }
            at_export = Some(matching);
            // Nothing after the export matters here, so the replay stops.
            Err(io::Error::other("the replay reached the export"))
        },
    );
    match at_export {
        Some(Some(route)) => Ok(route),
        Some(None) => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the archive replay does not reproduce the route state of the export receipt",
        )),
        None => {
            let error = replayed.err().map_or_else(
                || "the kept blocks do not hold the export".to_string(),
                |error| error.to_string(),
            );
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "the route has changed since the export and the archive replay failed ({error}); \
                     run this command on a data directory that keeps the batch archive from genesis, \
                     or from a history checkpoint below the export's height"
                ),
            ))
        }
    }
}

/// The route that holds the export. A packet hash does not name its route, so
/// two routes can hold the same one. Then the caller has to say which, whatever
/// the state of either export.
fn pftl_uniswap_route_with_export<'a>(
    ledger: &'a LedgerState,
    packet_hash: &str,
    route_id: Option<&str>,
) -> io::Result<&'a PftlUniswapConsensusRouteState> {
    let holders = ledger
        .pftl_uniswap_routes
        .iter()
        .filter(|route| route.export_packets.contains_key(packet_hash))
        .filter(|route| route_id.is_none_or(|id| route.route_id == id))
        .collect::<Vec<_>>();
    match holders[..] {
        [route] => Ok(route),
        [] => Err(io::Error::new(
            io::ErrorKind::NotFound,
            "PFTL-Uniswap export packet is unavailable",
        )),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "more than one route holds this export packet, name one with --route-id: {}",
                holders
                    .iter()
                    .map(|route| route.route_id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        )),
    }
}

fn build_pftl_uniswap_receipt_witness(
    options: PftlUniswapReceiptWitnessOptions,
) -> io::Result<PftlUniswapReceiptProofWitnessV1> {
    for (field, value) in [
        ("packet_hash", options.packet_hash.as_str()),
        (
            "prior_checkpoint_block_id",
            options.prior_checkpoint_block_id.as_str(),
        ),
    ] {
        validate_lower_hex_len(field, value, 96)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    }

    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let ledger = store.read_ledger()?;
    let blocks = store.read_blocks()?;

    let stored_route =
        pftl_uniswap_route_with_export(&ledger, &options.packet_hash, options.route_id.as_deref())?
            .clone();
    // A replayed route shows the packet as it left. The stored one says whether
    // it was minted or refunded since, and a settled export needs no new proof.
    let status = &stored_route.export_packets[&options.packet_hash].status;
    if status != PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("the export is already settled: {status}"),
        ));
    }
    let receipt = ledger
        .pftl_uniswap_receipts
        .iter()
        .find(|receipt| {
            receipt.transition == "export_debit"
                && receipt.route_id == stored_route.route_id
                && receipt.packet_hash.as_deref() == Some(options.packet_hash.as_str())
        })
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "finalized export-debit receipt is unavailable",
            )
        })?;
    let block = blocks
        .blocks
        .iter()
        .find(|block| block.header.height == receipt.block_height)
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "finalized export receipt block is unavailable",
            )
        })?;
    let route = pftl_uniswap_route_at_export(&store, &genesis, &blocks, stored_route, &receipt)?;
    let export = route
        .export_packets
        .get(&options.packet_hash)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "export packet is unavailable"))?;
    let receipt_root = block
        .header
        .pftl_uniswap_receipt_root
        .clone()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "export receipt block has no PFTL-Uniswap receipt root",
            )
        })?;
    let receipt_hashes = ledger
        .pftl_uniswap_receipts
        .iter()
        .filter(|candidate| candidate.block_height <= receipt.block_height)
        .map(|candidate| candidate.receipt_hash.clone())
        .collect::<Vec<_>>();
    let receipt_merkle_proof =
        pftl_uniswap_consensus_receipt_merkle_proof(&receipt_hashes, &receipt.receipt_hash)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let v2 = route.v2.as_ref().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "export route is not schema v2")
    })?;
    let policy = &v2.primary_market_policy;
    let policy_hash_bytes = hex_to_bytes(&policy.policy_hash)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    if policy_hash_bytes.len() != 48 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "primary policy hash must encode 48 bytes",
        ));
    }
    let mint_packet = PftlUniswapMintPacketV2 {
        route_config_digest: route.route_config_digest.clone(),
        source_packet_hash: export.packet_hash.clone(),
        reservation_id: export.reservation_id.clone().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "v2 export packet has no reservation ID",
            )
        })?,
        source_receipt_hash: receipt.receipt_hash.clone(),
        source_receipt_root: receipt_root,
        settlement_asset_id: route.settlement_asset_id.clone(),
        native_nav_asset_id: route.native_nav_asset_id.clone(),
        pricing_reserve_packet_hash: policy.pricing_reserve_packet_hash.clone(),
        policy_hash_commitment: bytes_to_hex(&Keccak256::digest(policy_hash_bytes)),
        route_epoch: v2.route_epoch,
        pricing_nav_epoch: policy.pricing_nav_epoch,
        deadline_seconds: export.destination_deadline_seconds,
        nonce: export.nonce.clone(),
        destination_chain_id: route.ethereum_chain_id,
        destination_controller: route.handoff_controller.clone(),
        wrapped_token: route.wrapped_navcoin_token.clone(),
        ethereum_recipient: export.ethereum_recipient.clone(),
        mint_amount_atoms: export.amount_atoms,
        settlement_value_atoms: export.settlement_value_atoms.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "v2 export packet has no settlement value",
            )
        })?,
    };
    mint_packet
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mint_packet_digest = mint_packet
        .evm_digest()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if export.ethereum_packet_digest.as_deref() != Some(mint_packet_digest.as_str()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "mint packet digest does not match the finalized export packet",
        ));
    }

    let segment = pfusdc_export_finality_segment(
        &store,
        &genesis,
        &governance,
        &blocks,
        options.prior_checkpoint_block_id,
        &block,
    )?;
    Ok(PftlUniswapReceiptProofWitnessV1 {
        schema: PFTL_UNISWAP_RECEIPT_PROOF_WITNESS_SCHEMA_V1.to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        genesis: genesis.clone(),
        protocol_version: genesis.protocol_version,
        prior_checkpoint_block_id: segment.prior_checkpoint_block_id,
        finality_ancestry: segment.finality_ancestry,
        block,
        committee_epoch: segment.committee_epoch,
        committee: segment.committee,
        receipt,
        receipt_merkle_proof,
        route_state_after: route,
        mint_packet,
    })
}

/// The V2 export guest's input for the proof-only checkpoint that ends at
/// `target_block_id`. The V1 segment carries the archived text of a transition
/// block only; this input also carries the archived text of every other
/// interior block and of the target, because the V2 guest opens each signed
/// payload hash against its text. The input is built here and not verified.
pub fn pftl_uniswap_checkpoint_proof_input_v2(
    options: PfUsdcCheckpointWitnessOptions,
) -> io::Result<postfiat_pftl_uniswap_proofs::v2::ExportProofInput> {
    use postfiat_pftl_uniswap_proofs::{
        v2::ExportProofInput, PftlUniswapCheckpointProofWitnessV1,
        PFTL_UNISWAP_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1,
    };

    validate_lower_hex_len(
        "prior_checkpoint_block_id",
        &options.prior_checkpoint_block_id,
        96,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    validate_lower_hex_len("target_block_id", &options.target_block_id, 96)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let blocks = store.read_blocks()?;
    let block = blocks
        .blocks
        .iter()
        .find(|candidate| candidate.header.block_hash == options.target_block_id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "target block is unavailable"))?;
    let mut segment = pfusdc_export_finality_segment(
        &store,
        &genesis,
        &governance,
        &blocks,
        options.prior_checkpoint_block_id,
        &block,
    )?;
    let archive = store.read_batch_archive()?;
    let target_payload_json =
        fill_archived_payloads(&archive, &mut segment.finality_ancestry, &block)?;
    Ok(ExportProofInput::Checkpoint {
        target_payload_json,
        witness: Box::new(PftlUniswapCheckpointProofWitnessV1 {
            schema: PFTL_UNISWAP_CHECKPOINT_PROOF_WITNESS_SCHEMA_V1.to_string(),
            chain_id: genesis.chain_id.clone(),
            genesis_hash: genesis_hash(&genesis),
            genesis: genesis.clone(),
            protocol_version: genesis.protocol_version,
            prior_checkpoint_block_id: segment.prior_checkpoint_block_id,
            finality_ancestry: segment.finality_ancestry,
            block,
            committee_epoch: segment.committee_epoch,
            committee: segment.committee,
        }),
    })
}

/// [`pftl_uniswap_checkpoint_proof_input_v2`], verified by the V2 export
/// guest's statement check before it is returned.
pub fn pftl_uniswap_checkpoint_witness_v2(
    options: PfUsdcCheckpointWitnessOptions,
) -> io::Result<postfiat_pftl_uniswap_proofs::v2::ExportProofInput> {
    let input = pftl_uniswap_checkpoint_proof_input_v2(options)?;
    input
        .verify()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(input)
}

pub(super) fn pfusdc_export_finality_segment(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    blocks: &BlockLog,
    prior_checkpoint_block_id: String,
    block: &BlockRecord,
) -> io::Result<ExportedFinalitySegment> {
    let commit = block.header.consensus_v2_commit.as_ref().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Tier-4 finality target has no consensus-v2 commit",
        )
    })?;
    let (consensus_committee, committee) =
        pfusdc_committee_at_height(store, genesis, governance, block.header.height)?;
    if consensus_committee.committee_root != commit.proposal.domain.committee_root {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "historical validator registry does not reproduce the finalized committee root",
        ));
    }
    let committee_epoch = commit.proposal.domain.committee_epoch;
    let ancestry_start = if prior_checkpoint_block_id == block.header.parent_hash {
        block.header.height
    } else {
        let prior_index = blocks
            .blocks
            .iter()
            .position(|candidate| candidate.header.block_hash == prior_checkpoint_block_id)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "prior Tier-4 checkpoint block is unavailable",
                )
            })?;
        let prior_height = blocks.blocks[prior_index].header.height;
        if prior_height >= block.header.height {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "prior Tier-4 checkpoint must precede the target block",
            ));
        }
        prior_height
            .checked_add(1)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "block height overflow"))?
    };
    let archive = store.read_batch_archive()?;
    let ancestry_blocks = blocks
        .blocks
        .iter()
        .filter(|candidate| {
            candidate.header.height >= ancestry_start
                && candidate.header.height < block.header.height
        })
        .collect::<Vec<_>>();
    let finality_ancestry = ancestry_blocks
        .iter()
        .enumerate()
        .map(|(index, candidate)| {
            let candidate_commit =
                candidate
                    .header
                    .consensus_v2_commit
                    .as_ref()
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Tier-4 ancestry block has no consensus-v2 commit",
                        )
                    })?;
            let (candidate_set, candidate_committee) =
                pfusdc_committee_at_height(store, genesis, governance, candidate.header.height)?;
            if candidate_commit.proposal.domain.committee_root != candidate_set.committee_root {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "historical registry does not reproduce ancestry committee root",
                ));
            }
            let next_block = ancestry_blocks.get(index + 1).copied().unwrap_or(&block);
            let next_height = next_block.header.height;
            let (next_set, next_committee) =
                pfusdc_committee_at_height(store, genesis, governance, next_height)?;
            let transition = next_set.committee_root != candidate_set.committee_root;
            let governance_payload_json = if transition {
                if candidate.header.batch_kind != BATCH_KIND_GOVERNANCE {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "committee changes without a finalized governance block",
                    ));
                }
                archive
                    .batches
                    .iter()
                    .find(|entry| {
                        entry.batch_kind == BATCH_KIND_GOVERNANCE
                            && entry.batch_id == candidate.header.batch_id
                    })
                    .map(|entry| entry.payload_json.clone())
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::NotFound,
                            "committee transition governance payload is unavailable",
                        )
                    })?
            } else {
                String::new()
            };
            Ok(PfUsdcEgressFinalityStepV1 {
                block: (*candidate).clone(),
                committee_epoch: candidate_commit.proposal.domain.committee_epoch,
                committee: candidate_committee,
                governance_payload_json,
                next_committee: if transition {
                    next_committee
                } else {
                    Vec::new()
                },
                next_committee_epoch: if transition {
                    next_block
                        .header
                        .consensus_v2_commit
                        .as_ref()
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "post-transition block has no consensus-v2 commit",
                            )
                        })?
                        .proposal
                        .domain
                        .committee_epoch
                } else {
                    0
                },
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok(ExportedFinalitySegment {
        prior_checkpoint_block_id,
        finality_ancestry,
        committee_epoch,
        committee,
    })
}

fn pfusdc_committee_at_height(
    store: &NodeStore,
    genesis: &Genesis,
    governance: &GovernanceState,
    height: u64,
) -> io::Result<(
    postfiat_ordering_fast::ConsensusV2ValidatorSet,
    Vec<ValidatorRegistryEntry>,
)> {
    if genesis.compact_votes_at(height) {
        let (names, registry) =
            consensus_artifacts::committee_for_vote_height(store, genesis, height)?;
        if genesis.validator_profile.is_some() {
            let (set, epoch) = consensus_artifacts::validator_set_for_height(
                genesis, governance, &registry, &names, height, 1,
            )?;
            if epoch != 1 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "egress requires genesis roster",
                ));
            }
            let entries = names
                .iter()
                .map(|id| {
                    let record = validator_registry_record(&registry, id)?;
                    Ok(ValidatorRegistryEntry {
                        node_id: id.clone(),
                        public_key_hex: record.public_key_hex.clone(),
                        algorithm_id: record.algorithm_id.clone(),
                        active: true,
                    })
                })
                .collect::<io::Result<_>>()?;
            return Ok((set, entries));
        }
        let (mut set, entries) = pfusdc_consensus_committee(&registry, &names)?;
        set.compact_vote_activation_height = genesis.compact_vote_activation_height;
        return Ok((set, entries));
    }
    let mut registry = read_validator_registry_replay_base(store)?;
    let mut validator_ids = local_validator_ids(genesis.validator_count)?;
    let mut updates = governance
        .validator_registry_updates
        .iter()
        .filter(|update| update.activation_height < height)
        .collect::<Vec<_>>();
    // Governance history order is consensus-significant when multiple
    // updates share an activation height. Stable sorting by height preserves
    // that archived order rather than inventing an update-id ordering.
    updates.sort_by_key(|update| update.activation_height);
    for update in updates {
        validator_ids = apply_historical_validator_registry_update_to_registry(
            genesis,
            &mut registry,
            update,
            height,
            "pfUSDC Tier-4 egress historical committee",
        )?;
    }
    pfusdc_consensus_committee(&registry, &validator_ids)
}

fn pfusdc_consensus_committee(
    registry: &ValidatorRegistry,
    validator_ids: &[String],
) -> io::Result<(
    postfiat_ordering_fast::ConsensusV2ValidatorSet,
    Vec<ValidatorRegistryEntry>,
)> {
    let committee = validator_ids
        .iter()
        .map(|validator_id| {
            let record = validator_registry_record(registry, validator_id)?;
            if record.algorithm_id != ML_DSA_65_ALGORITHM {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "Tier-4 egress committee contains a non-ML-DSA-65 validator",
                ));
            }
            Ok(ValidatorRegistryEntry {
                node_id: record.node_id.clone(),
                algorithm_id: record.algorithm_id.clone(),
                public_key_hex: record.public_key_hex.clone(),
                active: true,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let validators = committee
        .iter()
        .map(|record| postfiat_ordering_fast::ConsensusV2Validator {
            validator_id: record.node_id.clone(),
            public_key_hex: record.public_key_hex.clone(),
        })
        .collect();
    let consensus = postfiat_ordering_fast::ConsensusV2ValidatorSet::try_new(validators)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    Ok((consensus, committee))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn egress_export_compares_the_consensus_committee_root_not_registry_root() {
        let validators = (0..4)
            .map(|index| {
                let key = ml_dsa_65_keygen_from_seed(&[index as u8 + 1; 32]);
                ValidatorRegistryRecord {
                    node_id: format!("validator-{index}"),
                    algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                    public_key_hex: bytes_to_hex(&key.public_key),
                }
            })
            .collect::<Vec<_>>();
        let validator_ids = validators
            .iter()
            .map(|record| record.node_id.clone())
            .collect::<Vec<_>>();
        let registry = ValidatorRegistry { validators };
        let registry_root =
            validator_registry_root(&registry, &validator_ids).expect("registry root");
        let (consensus, witness_committee) =
            pfusdc_consensus_committee(&registry, &validator_ids).expect("consensus committee");

        assert_ne!(
            registry_root, consensus.committee_root,
            "different root domains must never be compared as equivalent"
        );
        assert_eq!(witness_committee.len(), validator_ids.len());
        assert!(witness_committee.iter().all(|record| record.active));
    }
}
