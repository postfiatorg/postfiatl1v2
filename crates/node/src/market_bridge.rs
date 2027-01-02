use super::*;

pub fn account(options: NodeOptions, address: &str) -> io::Result<Account> {
    let address = normalize_reader_address("address", address)?;
    let store = NodeStore::new(options.data_dir);
    let ledger = read_fastpay_ledger(&store)?;
    Ok(ledger
        .account(&address)
        .cloned()
        .unwrap_or_else(|| Account::new(&address, 0, None)))
}

pub fn receipts(options: ReceiptQueryOptions) -> io::Result<Vec<Receipt>> {
    let store = NodeStore::new(options.data_dir);
    let mut receipts = match keyed_receipts(&store, options.tx_id.as_deref())? {
        Some(receipts) => receipts,
        None => {
            let mut receipts = store.read_receipts()?;
            if let Some(tx_id) = options.tx_id {
                receipts.retain(|receipt| receipt.tx_id == tx_id);
            }
            receipts
        }
    };
    let limit = bounded_read_query_limit(options.limit, "receipts")?;
    if receipts.len() > limit {
        receipts = receipts[receipts.len() - limit..].to_vec();
    }
    Ok(receipts)
}

/// The receipts of one transaction by the store's receipt-id key, or `None`
/// when only the full scan answers: no transaction asked for, or the legacy
/// log.
fn keyed_receipts(store: &NodeStore, tx_id: Option<&str>) -> io::Result<Option<Vec<Receipt>>> {
    match tx_id {
        Some(tx_id) => store.read_receipts_for_tx_id(tx_id),
        None => Ok(None),
    }
}

pub fn verify_state(options: NodeOptions) -> io::Result<StateVerificationReport> {
    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = verify_governance(options.clone())?;
    let block_log = verify_blocks(options.clone())?;
    let bridge = verify_bridge(options.clone())?;
    let shielded = verify_shielded(options.clone())?;
    let mempool = verify_mempool(options)?;

    Ok(StateVerificationReport {
        schema: "postfiat-state-verification-v1".to_string(),
        verified: block_log.verified
            && governance.verified
            && bridge.verified
            && shielded.verified
            && mempool.verified,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        protocol_version: genesis.protocol_version,
        block_log,
        governance,
        bridge,
        shielded,
        mempool,
    })
}

pub fn export_market_ops_replay_bundle(
    options: MarketOpsReplayBundleExportOptions,
) -> io::Result<MarketOpsReplayBundle> {
    let store = NodeStore::new(options.data_dir);
    let ledger = store.read_ledger()?;
    let governance = store.read_governance()?;
    let record = ledger
        .market_ops_envelope(&options.asset_id, options.epoch)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "missing finalized market ops envelope for asset `{}` epoch `{}`",
                    options.asset_id, options.epoch
                ),
            )
        })?;
    let policy_inputs = record.policy_inputs.clone().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "finalized market ops envelope does not carry replay policy_inputs",
        )
    })?;
    let reserve_packet = ledger
        .nav_reserve_packets
        .iter()
        .find(|packet| {
            packet.asset_id == options.asset_id
                && packet.epoch == options.epoch
                && market_ops_reserve_packet_hash(&packet.reserve_packet_hash)
                    .is_ok_and(|hash| hash == record.envelope.reserve_packet_hash)
        })
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "missing source reserve packet for finalized market ops envelope",
            )
        })?;
    let bundle = MarketOpsReplayBundle {
        schema: MARKET_OPS_REPLAY_BUNDLE_SCHEMA.to_string(),
        asset_id: record.asset_id.clone(),
        epoch: record.epoch,
        reserve_packet,
        envelope: record.envelope.clone(),
        policy_inputs,
        reserve_packet_hash: bytes_to_hex(&record.envelope.reserve_packet_hash),
        supply_packet_hash: bytes_to_hex(&record.envelope.supply_packet_hash),
        evidence_root: bytes_to_hex(&record.envelope.evidence_root),
        program_id: bytes_to_hex(&record.envelope.program_id),
        policy_hash: bytes_to_hex(&record.envelope.policy_hash),
        parameter_hash: bytes_to_hex(&record.envelope.parameter_hash),
        previous_market_state_hash: bytes_to_hex(&record.envelope.previous_market_state_hash),
        expected_envelope_hash: record.envelope_hash.clone(),
        requirement_rounding: market_ops_requirement_rounding_label(
            market_ops_requirement_rounding_at(&governance, record.finalized_at_height),
        ),
    };
    replay_market_ops_bundle_data(&bundle)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    std::fs::create_dir_all(&options.bundle_dir)?;
    let bundle_file = market_ops_replay_bundle_file(&options.bundle_dir);
    if bundle_file.exists() && !options.overwrite {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "market ops replay bundle `{}` already exists; pass --overwrite to replace it",
                bundle_file.display()
            ),
        ));
    }
    let json = serde_json::to_string_pretty(&bundle).map_err(invalid_data)?;
    atomic_write(&bundle_file, format!("{json}\n"))?;
    Ok(bundle)
}

pub fn replay_market_ops_bundle(
    options: MarketOpsReplayBundleVerifyOptions,
) -> io::Result<MarketOpsReplayReport> {
    let bundle_file = market_ops_replay_bundle_file(&options.bundle_dir);
    let bundle: MarketOpsReplayBundle = read_json_file(&bundle_file, "market ops replay bundle")?;
    let computed_envelope_hash = replay_market_ops_bundle_data(&bundle)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(MarketOpsReplayReport {
        schema: MARKET_OPS_REPLAY_REPORT_SCHEMA.to_string(),
        bundle_file: bundle_file.display().to_string(),
        asset_id: bundle.asset_id,
        epoch: bundle.epoch,
        expected_envelope_hash: bundle.expected_envelope_hash,
        computed_envelope_hash,
        verified: true,
    })
}

pub fn market_ops_operation_bundle(
    options: MarketOpsOperationBundleOptions,
) -> io::Result<MarketOpsOperationBundle> {
    if options.encoding_version == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--encoding-version must be nonzero",
        ));
    }
    if options.evm_chain_id == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--evm-chain-id must be nonzero",
        ));
    }
    if options.data_window_start >= options.data_window_end {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--data-window-start must be before --data-window-end",
        ));
    }
    if options.valid_after > options.expires_at {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "--valid-after must be <= --expires-at",
        ));
    }
    if options.discount_trigger_bps > 10_000 || options.premium_trigger_bps > 10_000 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "market ops trigger bps values must be <= 10000",
        ));
    }

    let policy: MarketOpsPolicyRegistration =
        read_json_file(&options.policy_file, "market ops policy registration")?;
    policy
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let policy_inputs: MarketOpsPolicyInputs =
        read_json_file(&options.policy_inputs_file, "market ops policy inputs")?;
    policy_inputs
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let store = NodeStore::new(options.data_dir.clone());
    let ledger = store.read_ledger()?;
    // The envelope is checked at the height it is finalized: use the rule of
    // the next block. Across the activation height, rebuild the bundle.
    let requirement_rounding = {
        let genesis = store.read_genesis()?;
        let governance = store.read_governance()?;
        let tip = read_chain_tip_or_reconstruct_for_genesis(&store, &genesis)?;
        market_ops_requirement_rounding_at(&governance, tip.height.saturating_add(1))
    };
    let nav_asset = ledger.nav_asset(&options.asset_id).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("missing NAV asset `{}`", options.asset_id),
        )
    })?;
    let issuer = options
        .issuer
        .clone()
        .unwrap_or_else(|| nav_asset.issuer.clone());
    if issuer != nav_asset.issuer {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "market ops issuer must match the NAV asset issuer",
        ));
    }
    let epoch = options.epoch.unwrap_or(nav_asset.finalized_epoch);
    if epoch == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "NAV asset has no finalized epoch; cannot build market ops operations",
        ));
    }
    let reserve_packet = ledger
        .nav_reserve_packets
        .iter()
        .find(|packet| {
            packet.asset_id == options.asset_id
                && packet.epoch == epoch
                && packet.state == NAV_RESERVE_STATE_FINALIZED
                && (nav_asset.finalized_epoch != epoch
                    || packet.reserve_packet_hash == nav_asset.finalized_reserve_packet_hash)
        })
        .cloned()
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "missing finalized NAV reserve packet for asset `{}` epoch `{epoch}`",
                    options.asset_id
                ),
            )
        })?;

    let previous_market_state_hash = options
        .previous_market_state_hash
        .as_deref()
        .map(|value| market_ops_parse_hex_array::<32>("--previous-market-state-hash", value))
        .transpose()?
        .unwrap_or([0u8; 32]);
    let nonce = options
        .nonce
        .as_deref()
        .map(|value| market_ops_parse_hex_array::<32>("--nonce", value))
        .transpose()?
        .unwrap_or_else(|| {
            derive_market_ops_operation_nonce(
                &options.asset_id,
                epoch,
                &reserve_packet.reserve_packet_hash,
                &policy,
                options.data_window_start,
                options.data_window_end,
                options.expires_at,
            )
        });

    let template = MarketOpsEnvelope {
        encoding_version: options.encoding_version,
        chain_id: options.evm_chain_id,
        adapter_address: market_ops_parse_hex_array::<20>(
            "--adapter-address",
            &options.adapter_address,
        )?,
        vault_address: market_ops_parse_hex_array::<20>("--vault-address", &options.vault_address)?,
        mint_controller_address: market_ops_parse_hex_array::<20>(
            "--mint-controller-address",
            &options.mint_controller_address,
        )?,
        asset_id: market_ops_asset_id(&options.asset_id)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?,
        epoch,
        program_id: policy.program_id,
        policy_hash: policy.policy_hash,
        parameter_hash: policy.parameter_hash,
        reserve_packet_hash: market_ops_reserve_packet_hash(&reserve_packet.reserve_packet_hash)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
        supply_packet_hash: market_ops_supply_packet_hash(
            &options.asset_id,
            epoch,
            u128::from(reserve_packet.circulating_supply),
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
        evidence_root: market_ops_evidence_root(
            &policy_inputs.discount_observations,
            &policy_inputs.premium_observations,
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?,
        previous_market_state_hash,
        venue_id: policy.venue_id,
        pool_config_hash: policy.pool_config_hash,
        hook_code_hash: policy.hook_code_hash,
        nav_floor_usd_e8: 1,
        valid_global_supply_atoms: 1,
        verified_net_assets_usd_e8: 1,
        funded_alignment_reserve_usd_e8: options.funded_alignment_reserve_usd_e8,
        required_alignment_reserve_usd_e8: 1,
        max_reserve_deploy_usd_e8: 1,
        max_mint_atoms: 1,
        discount_trigger_bps: options.discount_trigger_bps,
        premium_trigger_bps: options.premium_trigger_bps,
        data_window_start: options.data_window_start,
        data_window_end: options.data_window_end,
        valid_after: options.valid_after,
        expires_at: options.expires_at,
        cooldown_seconds: options.cooldown_seconds,
        nonce,
    };
    let envelope = recompute_market_ops_replay_envelope(
        &options.asset_id,
        &reserve_packet,
        &template,
        &policy_inputs,
        requirement_rounding,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    envelope
        .validate_basic()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if !policy.accepts(&envelope) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "market ops policy does not accept the generated envelope",
        ));
    }
    let expected_envelope_hash = bytes_to_hex(&envelope.envelope_hash());
    let replay_bundle = MarketOpsReplayBundle {
        schema: MARKET_OPS_REPLAY_BUNDLE_SCHEMA.to_string(),
        asset_id: options.asset_id.clone(),
        epoch,
        reserve_packet: reserve_packet.clone(),
        envelope: envelope.clone(),
        policy_inputs: policy_inputs.clone(),
        reserve_packet_hash: bytes_to_hex(&envelope.reserve_packet_hash),
        supply_packet_hash: bytes_to_hex(&envelope.supply_packet_hash),
        evidence_root: bytes_to_hex(&envelope.evidence_root),
        program_id: bytes_to_hex(&envelope.program_id),
        policy_hash: bytes_to_hex(&envelope.policy_hash),
        parameter_hash: bytes_to_hex(&envelope.parameter_hash),
        previous_market_state_hash: bytes_to_hex(&envelope.previous_market_state_hash),
        expected_envelope_hash: expected_envelope_hash.clone(),
        requirement_rounding: market_ops_requirement_rounding_label(requirement_rounding),
    };
    replay_market_ops_bundle_data(&replay_bundle)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let policy_register_operation =
        AssetTransactionOperation::MarketOpsPolicyRegister(MarketOpsPolicyRegisterOperation {
            issuer: issuer.clone(),
            asset_id: options.asset_id.clone(),
            policy: policy.clone(),
        });
    policy_register_operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let market_ops_finalize_operation =
        AssetTransactionOperation::MarketOpsFinalize(MarketOpsFinalizeOperation {
            issuer: issuer.clone(),
            asset_id: options.asset_id.clone(),
            envelope_hash: expected_envelope_hash.clone(),
            envelope: envelope.clone(),
            policy_inputs: policy_inputs.clone(),
        });
    market_ops_finalize_operation
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;

    let bundle_dir = options.bundle_dir;
    let policy_register_operation_file = bundle_dir.join("policy-register.operation.json");
    let market_ops_finalize_operation_file = bundle_dir.join("market-ops-finalize.operation.json");
    let operation_bundle_file = bundle_dir.join("operation-bundle.json");
    let replay_dir = bundle_dir.join("replay");
    let replay_bundle_file = market_ops_replay_bundle_file(&replay_dir);
    let commands_file = bundle_dir.join("commands.sh");
    let files = [
        policy_register_operation_file.clone(),
        market_ops_finalize_operation_file.clone(),
        operation_bundle_file.clone(),
        replay_bundle_file.clone(),
        commands_file.clone(),
    ];
    if !options.overwrite {
        if let Some(existing) = files.iter().find(|path| path.exists()) {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "market ops operation bundle file `{}` already exists; pass --overwrite to replace it",
                    existing.display()
                ),
            ));
        }
    }
    std::fs::create_dir_all(&bundle_dir)?;
    std::fs::create_dir_all(&replay_dir)?;
    vault_bridge_write_json_file(&policy_register_operation_file, &policy_register_operation)?;
    vault_bridge_write_json_file(
        &market_ops_finalize_operation_file,
        &market_ops_finalize_operation,
    )?;
    vault_bridge_write_json_file(&replay_bundle_file, &replay_bundle)?;
    let relay_commands = market_ops_operation_relay_commands();
    let commands_script = market_ops_operation_relay_commands_script(&relay_commands);
    atomic_write(&commands_file, commands_script)?;

    let bundle = MarketOpsOperationBundle {
        schema: MARKET_OPS_OPERATION_BUNDLE_SCHEMA.to_string(),
        asset_id: options.asset_id,
        issuer,
        epoch,
        reserve_packet_hash: reserve_packet.reserve_packet_hash,
        supply_packet_hash: bytes_to_hex(&envelope.supply_packet_hash),
        evidence_root: bytes_to_hex(&envelope.evidence_root),
        expected_envelope_hash,
        policy,
        policy_inputs,
        envelope,
        policy_register_operation,
        market_ops_finalize_operation,
        policy_register_operation_file: policy_register_operation_file.display().to_string(),
        market_ops_finalize_operation_file: market_ops_finalize_operation_file
            .display()
            .to_string(),
        replay_bundle_file: replay_bundle_file.display().to_string(),
        commands_file: commands_file.display().to_string(),
        relay_commands,
    };
    vault_bridge_write_json_file(&operation_bundle_file, &bundle)?;
    Ok(bundle)
}

pub fn market_ops_status(options: MarketOpsStatusOptions) -> io::Result<MarketOpsPublicStatus> {
    let store = NodeStore::new(options.data_dir.clone());
    let chain_status = status(NodeOptions {
        data_dir: options.data_dir,
    })?;
    let ledger = store.read_ledger()?;
    let record = match options.epoch {
        Some(epoch) => ledger
            .market_ops_envelope(&options.asset_id, epoch)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "missing finalized market ops envelope for asset `{}` epoch `{epoch}`",
                        options.asset_id
                    ),
                )
            })?,
        None => ledger
            .market_ops_envelopes
            .iter()
            .filter(|record| record.asset_id == options.asset_id)
            .max_by_key(|record| record.epoch)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!(
                        "missing finalized market ops envelope for asset `{}`",
                        options.asset_id
                    ),
                )
            })?,
    };

    build_market_ops_public_status(&ledger, record, chain_status.block_height, unix_now())
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn vault_bridge_status(
    options: VaultBridgeStatusOptions,
) -> io::Result<VaultBridgeStatusReport> {
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let tip = store.read_chain_tip()?;
    let ledger = store.read_ledger()?;
    let shielded = store.read_shielded()?;
    let nav_asset = ledger.nav_asset(&options.asset_id).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!("missing NAV asset `{}`", options.asset_id),
        )
    })?;
    let issued_supply_atoms =
        issued_asset_supply_for_status(&ledger, &shielded, &options.asset_id)?;
    let orchard_supply_atoms = shielded
        .orchard
        .as_ref()
        .map(|pool| {
            pool.asset_orchard_balances
                .iter()
                .try_fold(0_u64, |total, balance| {
                    let belongs_to_family =
                        balance.asset_id == options.asset_id
                            || ledger.asset_definition(&balance.asset_id).is_some_and(
                                |definition| definition.asset_family_id == options.asset_id,
                            );
                    total
                        .checked_add(if belongs_to_family {
                            balance.live_total
                        } else {
                            0
                        })
                        .ok_or_else(|| {
                            io::Error::new(
                                io::ErrorKind::InvalidData,
                                "pfUSDC family Orchard supply overflow",
                            )
                        })
                })
        })
        .transpose()?
        .unwrap_or(0);
    let transparent_supply_atoms = issued_supply_atoms
        .checked_sub(orchard_supply_atoms)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Orchard supply exceeds global supply",
            )
        })?;
    let source_root =
        vault_bridge_source_root_for_asset(&ledger.vault_bridge_bucket_states, &options.asset_id)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

    let mut buckets = ledger
        .vault_bridge_bucket_states
        .iter()
        .filter(|bucket| bucket.asset_id == options.asset_id)
        .collect::<Vec<_>>();
    buckets.sort_by(|left, right| left.bucket_id.cmp(&right.bucket_id));

    let mut receipts = ledger
        .vault_bridge_receipts
        .iter()
        .filter(|receipt| receipt.asset_id == options.asset_id)
        .collect::<Vec<_>>();
    receipts.sort_by(|left, right| left.receipt_id.cmp(&right.receipt_id));

    let mut bridge_deposits = ledger
        .vault_bridge_deposits
        .iter()
        .filter(|record| record.asset_id == options.asset_id)
        .collect::<Vec<_>>();
    bridge_deposits.sort_by(|left, right| left.evidence_root.cmp(&right.evidence_root));

    let mut allocations = ledger
        .vault_bridge_allocations
        .iter()
        .filter(|allocation| allocation.asset_id == options.asset_id)
        .collect::<Vec<_>>();
    allocations.sort_by(|left, right| left.allocation_id.cmp(&right.allocation_id));

    let mut redemptions = ledger
        .vault_bridge_redemptions
        .iter()
        .filter(|redemption| redemption.asset_id == options.asset_id)
        .collect::<Vec<_>>();
    redemptions.sort_by(|left, right| left.redemption_id.cmp(&right.redemption_id));

    let counted_value_atoms =
        vault_bridge_counted_value_for_asset(&ledger.vault_bridge_bucket_states, &options.asset_id)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let unallocated_counted_capacity_atoms = receipts
        .iter()
        .filter(|receipt| {
            buckets.iter().any(|bucket| {
                bucket.bucket_id == receipt.bucket_id
                    && bucket.status == VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
            })
        })
        .try_fold(0_u64, |total, receipt| {
            let available = receipt
                .available_counted_value()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            total.checked_add(available).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "vault bridge asset unallocated receipt capacity overflowed",
                )
            })
        })?;

    let bucket_rows = buckets
        .iter()
        .map(|bucket| {
            let allocated = bucket
                .allocated_atoms()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let unallocated = if bucket.status == VAULT_BRIDGE_BUCKET_STATUS_ACTIVE {
                bucket
                    .counted_value_atoms
                    .checked_sub(allocated)
                    .ok_or_else(|| {
                        io::Error::new(
                            io::ErrorKind::InvalidData,
                            "vault bridge asset active bucket allocated atoms exceed counted value",
                        )
                    })?
            } else {
                0
            };
            let route = governance
                .authorized_vault_bridge_route_profile(&options.asset_id, &bucket.policy_hash)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let source_series_id = route
                .profile
                .bucket_source_series_id(&genesis.chain_id, bucket)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            let redeemable_claim_atoms = u64::try_from(
                u128::from(allocated) * u128::from(bucket.impairment_factor_bps) / 10_000,
            )
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "redeemable claim overflow"))?;
            Ok(VaultBridgeBucketStatusRow {
                bucket_id: bucket.bucket_id.clone(),
                source_series_id,
                source_domain: bucket.source_domain.clone(),
                policy_hash: bucket.policy_hash.clone(),
                gross_receipt_atoms: bucket.gross_receipt_atoms,
                counted_value_atoms: bucket.counted_value_atoms,
                outstanding_vault_bridge_atoms: bucket.outstanding_vault_bridge_atoms,
                nav_subscription_allocations_atoms: bucket.nav_subscription_allocations_atoms,
                redemption_queue_atoms: bucket.redemption_queue_atoms,
                other_allocations_atoms: bucket.other_allocations_atoms,
                unallocated_counted_capacity_atoms: unallocated,
                impairment_factor_bps: bucket.impairment_factor_bps,
                redeemable_claim_atoms,
                redeemable_at_par: bucket.status == VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
                    && bucket.impairment_factor_bps == 10_000,
                status: bucket.status.clone(),
                last_packet_epoch: bucket.last_packet_epoch,
                last_updated_height: bucket.last_updated_height,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    let healthy_allocated_atoms = bucket_rows
        .iter()
        .filter(|row| row.redeemable_at_par)
        .try_fold(0_u64, |total, row| {
            total
                .checked_add(
                    row.outstanding_vault_bridge_atoms
                        .checked_add(row.nav_subscription_allocations_atoms)
                        .and_then(|value| value.checked_add(row.redemption_queue_atoms))
                        .and_then(|value| value.checked_add(row.other_allocations_atoms))
                        .ok_or_else(|| {
                            io::Error::new(io::ErrorKind::InvalidData, "bucket allocation overflow")
                        })?,
                )
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "healthy allocation overflow")
                })
        })?;
    let impaired_allocated_atoms = bucket_rows
        .iter()
        .filter(|row| !row.redeemable_at_par)
        .try_fold(0_u64, |total, row| {
            total
                .checked_add(
                    row.outstanding_vault_bridge_atoms
                        .checked_add(row.nav_subscription_allocations_atoms)
                        .and_then(|value| value.checked_add(row.redemption_queue_atoms))
                        .and_then(|value| value.checked_add(row.other_allocations_atoms))
                        .ok_or_else(|| {
                            io::Error::new(io::ErrorKind::InvalidData, "bucket allocation overflow")
                        })?,
                )
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "impaired allocation overflow")
                })
        })?;

    let receipt_rows = receipts
        .iter()
        .map(|receipt| {
            let bridge_deposit_evidence_root = receipt
                .bridge_deposit_evidence
                .as_ref()
                .map(vault_bridge_deposit_evidence_root)
                .transpose()
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            Ok(VaultBridgeReceiptStatusRow {
                receipt_id: receipt.receipt_id.clone(),
                bucket_id: receipt.bucket_id.clone(),
                source_domain: receipt.source_domain.clone(),
                source_asset: receipt.source_asset.clone(),
                claim_type: receipt.claim_type.clone(),
                amount_atoms: receipt.amount_atoms,
                haircut_bps: receipt.haircut_bps,
                counted_value_atoms: receipt.counted_value_atoms,
                allocated_value_atoms: receipt.allocated_value_atoms,
                unallocated_value_atoms: if buckets.iter().any(|bucket| {
                    bucket.bucket_id == receipt.bucket_id
                        && bucket.status == VAULT_BRIDGE_BUCKET_STATUS_ACTIVE
                }) {
                    receipt
                        .available_counted_value()
                        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
                } else {
                    0
                },
                status: receipt.status.clone(),
                created_at_height: receipt.created_at_height,
                counted_at_height: receipt.counted_at_height,
                expires_at_height: receipt.expires_at_height,
                source_tx_or_attestation: receipt.source_tx_or_attestation.clone(),
                finality_ref: receipt.finality_ref.clone(),
                vault_id: receipt.vault_id.clone(),
                bridge_deposit_evidence_root,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;

    let bridge_deposit_rows = bridge_deposits
        .iter()
        .map(|record| {
            let mut attestations = record.attestations.iter().collect::<Vec<_>>();
            attestations.sort_by(|left, right| left.attestor.cmp(&right.attestor));
            let pass_attestation_count = attestations
                .iter()
                .filter(|attestation| attestation.pass)
                .count() as u64;
            let fail_attestation_count = attestations
                .iter()
                .filter(|attestation| !attestation.pass)
                .count() as u64;
            VaultBridgeDepositStatusRow {
                evidence_root: record.evidence_root.clone(),
                policy_hash: record.policy_hash.clone(),
                source_proof_kind: record.source_proof_kind.clone(),
                source_proof_hash: record.source_proof_hash.clone(),
                source_public_values_hash: record.source_public_values_hash.clone(),
                source_chain_id: record.evidence.source_chain_id,
                vault_address: record.evidence.vault_address.clone(),
                token_address: record.evidence.token_address.clone(),
                depositor: record.evidence.depositor.clone(),
                pftl_recipient: record.evidence.pftl_recipient.clone(),
                amount_atoms: record.evidence.amount_atoms,
                deposit_id: record.evidence.deposit_id.clone(),
                block_hash: record.evidence.block_hash.clone(),
                tx_hash: record.evidence.tx_hash.clone(),
                log_index: record.evidence.log_index,
                proposer: record.proposer.clone(),
                status: record.status.clone(),
                submitted_at_height: record.submitted_at_height,
                finalized_at_height: record.finalized_at_height,
                expires_at_height: record.expires_at_height,
                challenger: record.challenger.clone(),
                challenge_hash: record.challenge_hash.clone(),
                challenge_bond: record.challenge_bond,
                pass_attestation_count,
                fail_attestation_count,
                attestations: attestations
                    .into_iter()
                    .map(|attestation| VaultBridgeDepositAttestationStatusRow {
                        attestor: attestation.attestor.clone(),
                        pass: attestation.pass,
                        observation_root: attestation.observation_root.clone(),
                        attested_at_height: attestation.attested_at_height,
                    })
                    .collect(),
            }
        })
        .collect::<Vec<_>>();

    let allocation_rows = allocations
        .iter()
        .map(|allocation| {
            let remaining_atoms = allocation
                .amount_atoms
                .checked_sub(allocation.released_atoms)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "vault bridge allocation `{}` released atoms exceed amount",
                            allocation.allocation_id
                        ),
                    )
                })?;
            Ok(VaultBridgeAllocationStatusRow {
                allocation_id: allocation.allocation_id.clone(),
                receipt_id: allocation.receipt_id.clone(),
                bucket_id: allocation.bucket_id.clone(),
                amount_atoms: allocation.amount_atoms,
                released_atoms: allocation.released_atoms,
                remaining_atoms,
                purpose: allocation.purpose.clone(),
                consumer_id: allocation.consumer_id.clone(),
                created_at_height: allocation.created_at_height,
                retired_at_height: allocation.retired_at_height,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;

    let redemption_rows = redemptions
        .iter()
        .map(|redemption| VaultBridgeRedemptionStatusRow {
            redemption_id: redemption.redemption_id.clone(),
            asset_id: redemption.asset_id.clone(),
            owner: redemption.owner.clone(),
            owner_sequence: redemption.owner_sequence,
            issuer: redemption.issuer.clone(),
            bucket_id: redemption.bucket_id.clone(),
            amount_atoms: redemption.amount_atoms,
            epoch: redemption.epoch,
            reserve_packet_hash: redemption.reserve_packet_hash.clone(),
            destination_ref: redemption.destination_ref.clone(),
            settled_atoms: redemption.settled_atoms,
            state: redemption.state.clone(),
            created_at_height: redemption.created_at_height,
            settlement_receipt_hash: redemption.settlement_receipt_hash.clone(),
            burn_tx_id: redemption.withdrawal_packet.burn_tx_id.clone(),
            withdrawal_recipient: redemption.withdrawal_packet.recipient.clone(),
            withdrawal_evidence_root: redemption.withdrawal_packet.evidence_root.clone(),
            withdrawal_packet_hash: redemption.withdrawal_packet_hash.clone(),
            withdrawal_packet_evm_digest: redemption.withdrawal_packet_evm_digest.clone(),
        })
        .collect::<Vec<_>>();

    let compatibility =
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    let source_series_enforced = compatibility.pfusdc_source_series_active(tip.height);
    Ok(VaultBridgeStatusReport {
        schema: VAULT_BRIDGE_STATUS_REPORT_SCHEMA.to_string(),
        asset_id: options.asset_id,
        issuer: nav_asset.issuer.clone(),
        proof_profile: nav_asset.proof_profile.clone(),
        valuation_unit: nav_asset.valuation_unit.clone(),
        finalized_epoch: nav_asset.finalized_epoch,
        nav_per_unit: nav_asset.nav_per_unit,
        circulating_supply: nav_asset.circulating_supply,
        finalized_reserve_packet_hash: nav_asset.finalized_reserve_packet_hash.clone(),
        issued_supply_atoms,
        transparent_supply_atoms,
        orchard_supply_atoms,
        counted_value_atoms,
        healthy_allocated_atoms,
        impaired_allocated_atoms,
        source_series_enforced,
        display_family_classification: if source_series_enforced {
            "mixed_legacy_pooled_and_source_series".to_string()
        } else {
            "legacy_pooled".to_string()
        },
        unallocated_counted_capacity_atoms,
        source_root,
        bucket_count: bucket_rows.len() as u64,
        receipt_count: receipt_rows.len() as u64,
        bridge_deposit_count: bridge_deposit_rows.len() as u64,
        allocation_count: allocation_rows.len() as u64,
        redemption_count: redemption_rows.len() as u64,
        buckets: bucket_rows,
        receipts: receipt_rows,
        bridge_deposits: bridge_deposit_rows,
        allocations: allocation_rows,
        redemptions: redemption_rows,
        disclosure: VAULT_BRIDGE_STATUS_DISCLOSURE.to_string(),
    })
}

pub fn pfusdc_ingress_preflight(
    mut options: PfusdcIngressPreflightOptions,
) -> io::Result<PfusdcIngressPreflightReport> {
    if options.amount_atoms == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pfUSDC ingress amount must be positive",
        ));
    }
    validate_lower_hex_len(
        "pfUSDC ingress asset id",
        &options.asset_id,
        ISSUED_ASSET_ID_HEX_LEN,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    options.pftl_recipient =
        normalize_reader_address("pfUSDC ingress recipient", &options.pftl_recipient)?;
    if options.ethereum_depositor.len() != 42
        || !options.ethereum_depositor.starts_with("0x")
        || !options.ethereum_depositor[2..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pfUSDC ingress Ethereum depositor must be a lowercase 0x-prefixed address",
        ));
    }

    let store = NodeStore::new(&options.data_dir);
    let genesis = store.read_genesis()?;
    let governance = store.read_governance()?;
    let mut ledger = store.read_ledger()?;
    let shielded = store.read_shielded()?;
    let route = vault_bridge_route(VaultBridgeRouteOptions {
        data_dir: options.data_dir.clone(),
        asset_id: options.asset_id.clone(),
    })?;
    let quote_height = route
        .current_height
        .checked_add(1)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "quote height overflow"))?;
    let expires_at_height = quote_height
        .checked_add(8)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "quote expiry overflow"))?;
    if expires_at_height >= route.profile.expires_at_height {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "governed route expires before the ingress quote",
        ));
    }
    let nav_asset = ledger
        .nav_asset(&options.asset_id)
        .cloned()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "pfUSDC NAV asset is missing"))?;
    let orchard_balances = shielded
        .orchard
        .as_ref()
        .map_or(&[][..], |pool| pool.asset_orchard_balances.as_slice());
    let orchard_supply_atoms = orchard_balances.iter().try_fold(0_u64, |total, balance| {
        let belongs_to_family = balance.asset_id == options.asset_id
            || ledger
                .asset_definition(&balance.asset_id)
                .is_some_and(|definition| definition.asset_family_id == options.asset_id);
        total
            .checked_add(if belongs_to_family {
                balance.live_total
            } else {
                0
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "pfUSDC family Orchard supply overflow",
                )
            })
    })?;
    let global_supply_before_atoms =
        issued_asset_supply_for_status(&ledger, &shielded, &options.asset_id)?;
    let transparent_supply_atoms = global_supply_before_atoms
        .checked_sub(orchard_supply_atoms)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Orchard supply exceeds global supply",
            )
        })?;
    let state_root = current_replicated_state_root(&store, &genesis)?;
    let compatibility =
        asset_execution_compatibility_for_genesis_and_governance(&genesis, &governance);
    let activation_height =
        orchard_aware_bridge_claim_activation_height_for_chain(&genesis, &governance);
    let activation_active = compatibility.orchard_aware_bridge_claim_active(quote_height);
    let source_series_activation_height =
        pfusdc_source_series_activation_height_for_chain(&genesis, &governance);
    let source_series_active = compatibility.pfusdc_source_series_active(quote_height);

    let finalized_unclaimed_backing_before_atoms = ledger
        .vault_bridge_route_backing(&options.asset_id)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .into_iter()
        .find(|row| row.route_id == route.profile.route_id)
        .map(|row| row.finalized_unclaimed())
        .transpose()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .unwrap_or(0);
    let finalized_unclaimed_backing_after_deposit_atoms = finalized_unclaimed_backing_before_atoms
        .checked_add(options.amount_atoms)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "route backing overflow"))?;

    let route_binding = vault_bridge_route_binding(&route.profile_hash, route.profile.route_epoch)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut evidence = VaultBridgeDepositEvidence {
        source_chain_id: route.profile.source_chain_id,
        vault_address: route.profile.vault_address.clone(),
        token_address: route.profile.token_address.clone(),
        depositor: options.ethereum_depositor.clone(),
        pftl_recipient_hash: vault_bridge_pftl_recipient_hash(&options.pftl_recipient)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?,
        pftl_recipient: options.pftl_recipient.clone(),
        amount_atoms: options.amount_atoms,
        nonce: "11".repeat(32),
        route_binding,
        deposit_id: String::new(),
        block_hash: "22".repeat(32),
        tx_hash: "33".repeat(32),
        log_index: 0,
    };
    evidence.deposit_id = vault_bridge_deposit_id(&evidence)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let evidence_root = vault_bridge_deposit_evidence_root(&evidence)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let source_domain = evidence.source_domain();
    let mut record = VaultBridgeDepositRecord::new_with_source_nullifier(
        options.asset_id.clone(),
        evidence_root.clone(),
        evidence,
        route.profile_hash.clone(),
        SOURCE_PROOF_KIND_SP1_ETHEREUM_FINALITY_V1,
        "44".repeat(48),
        "55".repeat(48),
        "66".repeat(32),
        nav_asset.issuer.clone(),
        quote_height,
        route.profile.expires_at_height,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    record.status = VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED.to_string();
    record.finalized_at_height = quote_height;
    record
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;

    let source_series_id = pfusdc_source_series_id(
        &genesis.chain_id,
        &options.asset_id,
        route.profile.source_chain_id,
        &route.profile.vault_address,
        &route.profile.token_address,
        route.profile.route_epoch,
        &route.profile_hash,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let bucket_before = ledger.vault_bridge_bucket_states.iter().find(|bucket| {
        bucket.asset_id == options.asset_id
            && bucket.source_domain == source_domain
            && bucket.policy_hash == route.profile_hash
    });
    let source_bucket_id = bucket_before.map(|bucket| bucket.bucket_id.clone());
    let source_counted_before_atoms = bucket_before.map_or(0, |bucket| bucket.counted_value_atoms);
    let source_allocated_before_atoms = bucket_before
        .map(|bucket| bucket.allocated_atoms())
        .transpose()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?
        .unwrap_or(0);

    ledger.vault_bridge_deposits.push(record);
    let operation = VaultBridgeDepositClaimOperation {
        claimer: nav_asset.issuer.clone(),
        asset_id: options.asset_id.clone(),
        evidence_root,
        policy_hash: route.profile_hash.clone(),
        route_epoch: if compatibility.pfusdc_source_series_active(quote_height) {
            route.profile.route_epoch
        } else {
            0
        },
        recipient: options.pftl_recipient.clone(),
        amount_atoms: options.amount_atoms,
    };
    let simulation = simulate_vault_bridge_deposit_claim(
        &genesis,
        &ledger,
        &operation,
        quote_height,
        compatibility,
        orchard_balances,
    );

    let mut ready = false;
    let mut code = "pfusdc_ingress_preflight_failed".to_string();
    let mut explanation = "the exact pfUSDC claim transition is not executable".to_string();
    let mut global_supply_after_atoms = None;
    let mut checkpoint_after_atoms = None;
    let mut source_counted_after_atoms = None;
    let mut source_allocated_after_atoms = None;
    let mut resulting_bucket_id = source_bucket_id;
    if let Ok(simulated) = simulation {
        let cap_result = verify_global_issued_asset_supply_caps(&simulated, &shielded);
        match cap_result {
            Ok(()) => {
                let global_after =
                    global_issued_asset_supply(&simulated, &shielded, &options.asset_id)?;
                let bucket_after = simulated.vault_bridge_bucket_states.iter().find(|bucket| {
                    bucket.asset_id == options.asset_id
                        && bucket.source_domain == source_domain
                        && bucket.policy_hash == route.profile_hash
                });
                global_supply_after_atoms = Some(global_after);
                checkpoint_after_atoms = simulated
                    .nav_asset(&options.asset_id)
                    .map(|asset| asset.circulating_supply);
                source_counted_after_atoms = bucket_after.map(|bucket| bucket.counted_value_atoms);
                source_allocated_after_atoms = bucket_after
                    .map(|bucket| bucket.allocated_atoms())
                    .transpose()
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                resulting_bucket_id = bucket_after.map(|bucket| bucket.bucket_id.clone());
                ready = activation_active && source_series_active;
                if ready {
                    code = "ready".to_string();
                    explanation =
                        "the exact proof-backed claim transition and global supply invariant pass"
                            .to_string();
                } else if !activation_active {
                    code = "orchard_aware_bridge_claim_not_active".to_string();
                    explanation = "the candidate binary contains the repair but its governed activation is not live"
                        .to_string();
                } else {
                    code = "pfusdc_source_series_not_active".to_string();
                    explanation = "the exact claim passes, but source-series issuance is not yet governed active"
                        .to_string();
                }
            }
            Err(error) => {
                code = "global_issued_supply_cap_exceeded".to_string();
                explanation = error.to_string();
            }
        }
    } else if let Err((failure_code, message)) = simulation {
        code = failure_code.to_string();
        explanation = message;
    }

    let quote_preimage = format!(
        "state_root={state_root}\nheight={quote_height}\nexpiry={expires_at_height}\nasset={}\nroute={}\nrecipient={}\ndepositor={}\namount={}\nready={}\ncode={}\n",
        options.asset_id,
        route.profile_hash,
        options.pftl_recipient,
        options.ethereum_depositor,
        options.amount_atoms,
        ready,
        code,
    );
    // The digest is deliberately bytes32 so the wallet can bind the exact
    // terminal-claim simulation into the Ethereum vault deposit nonce.  The
    // domain separator and NUL byte match the protocol's other domain-hashed
    // artifacts while retaining EVM bytes32 compatibility.
    let mut quote_hasher = Sha256::new();
    quote_hasher.update(b"postfiat.pfusdc.ingress_quote.v1");
    quote_hasher.update([0]);
    quote_hasher.update(quote_preimage.as_bytes());
    let quote_digest = bytes_to_hex(&quote_hasher.finalize());
    Ok(PfusdcIngressPreflightReport {
        schema: "postfiat.pfusdc_ingress_preflight.v1".to_string(),
        ready,
        code,
        explanation,
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(&genesis),
        asset_id: options.asset_id,
        route_id: route.profile.route_id,
        route_profile_hash: route.profile_hash,
        route_epoch: route.profile.route_epoch,
        route_activation_height: route.profile.activation_height,
        orchard_aware_claim_activation_height: activation_height,
        orchard_aware_claim_active: activation_active,
        source_series_activation_height,
        source_series_active,
        pftl_recipient: options.pftl_recipient,
        ethereum_depositor: options.ethereum_depositor,
        amount_atoms: options.amount_atoms,
        quote_height,
        expires_at_height,
        state_root,
        transparent_supply_atoms,
        orchard_supply_atoms,
        global_supply_before_atoms,
        global_supply_after_atoms,
        checkpoint_before_atoms: nav_asset.circulating_supply,
        checkpoint_after_atoms,
        source_series_id,
        source_bucket_id: resulting_bucket_id,
        source_counted_before_atoms,
        source_allocated_before_atoms,
        source_counted_after_atoms,
        source_allocated_after_atoms,
        finalized_unclaimed_backing_before_atoms,
        finalized_unclaimed_backing_after_deposit_atoms,
        quote_digest,
    })
}

pub const VAULT_BRIDGE_ROUTE_NOT_ACTIVATED: &str = "vault_bridge_route_not_activated";

fn committed_route_ledger(
    genesis: &Genesis,
    _store: &NodeStore,
    snapshot: &postfiat_storage::transactional::TransactionalReadSnapshot,
) -> io::Result<std::sync::Arc<LedgerState>> {
    // Engine chains intentionally omit the redb ledger row. Never fall back to
    // a different tip (or a legacy file) if either backend fails validation.
    if genesis.ledger_engine_activation_height.is_some() {
        #[cfg(feature = "keyed-ledger")]
        return crate::keyed_ledger::runtime::parent_at_snapshot(_store, genesis, snapshot);
        #[cfg(not(feature = "keyed-ledger"))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ledger engine genesis requires a keyed-ledger node",
        ));
    }
    snapshot
        .current_state("ledger")?
        .map(std::sync::Arc::new)
        .ok_or_else(|| io::Error::other("missing committed ledger"))
}

pub fn vault_bridge_route(options: VaultBridgeRouteOptions) -> io::Result<VaultBridgeRouteReport> {
    let store = NodeStore::new(options.data_dir);
    let genesis = store.read_genesis()?;
    let (governance, ledger, shielded, tip) = if store.transactional_storage_active()? {
        let database = store.transactional_store()?;
        let snapshot = database.read_snapshot()?;
        let tip = snapshot.chain_tip();
        validate_chain_tip_domain(&tip, &genesis)?;
        (
            snapshot
                .current_state("governance")?
                .ok_or_else(|| io::Error::other("missing committed governance"))?,
            committed_route_ledger(&genesis, &store, &snapshot)?,
            snapshot
                .current_state::<ShieldedState>("shielded")?
                .ok_or_else(|| io::Error::other("missing committed shielded state"))?,
            tip,
        )
    } else {
        let _store_lease = store.transactional_store_lease()?;
        let _lock = store.lock_ordered_commit()?;
        if store.read_ordered_commit_journal_raw()?.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::WouldBlock,
                "ordered commit awaits recovery",
            ));
        }
        (
            store.read_governance()?,
            store.read_block_ledger()?,
            store.read_shielded()?,
            read_chain_tip_or_reconstruct_for_genesis_read_only(&store, &genesis)?,
        )
    };
    vault_bridge_route_at_height(
        &genesis,
        &governance,
        &ledger,
        shielded.asset_orchard_balances(),
        tip.height,
        &options.asset_id,
    )
}

pub(super) fn vault_bridge_route_at_height(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    orchard_balances: &[postfiat_types::AssetOrchardAssetBalance],
    height: u64,
    asset_id: &str,
) -> io::Result<VaultBridgeRouteReport> {
    validate_lower_hex_len(
        "vault bridge route asset id",
        asset_id,
        ISSUED_ASSET_ID_HEX_LEN,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    // The existing RPC accepts either the family id or an individual source-series id.
    let series = ledger
        .asset_definition(asset_id)
        .filter(|asset| !asset.source_bucket_id.is_empty() && asset.source_series_id == asset_id);
    let bucket = series
        .map(|asset| {
            ledger
                .vault_bridge_bucket(&asset.source_bucket_id)
                .filter(|b| b.asset_id == asset.asset_family_id)
                .ok_or_else(|| io::Error::other("source series has no matching backing bucket"))
        })
        .transpose()?;
    let family = bucket.map_or(asset_id, |b| b.asset_id.as_str());
    let deny = |error: String| io::Error::new(io::ErrorKind::PermissionDenied, error);
    let inactive = |reason: &str| {
        deny(format!(
            "{VAULT_BRIDGE_ROUTE_NOT_ACTIVATED}: vault bridge route not activated for asset {asset_id} at height {height}: {reason}"
        ))
    };
    // Classify only absence and inactive windows. Ambiguous or invalid
    // authorizations and mismatched backing remain verification errors.
    let route_error = |error: String| match error.as_str() {
        "vault bridge route authority is not activated"
        | "vault bridge route authority is not active at this height"
        | "vault bridge route has no active governed profile"
        | "vault bridge route profile is not governed"
        | "latest vault bridge route profile is expired" => inactive(&error),
        _ => deny(error),
    };
    let is_solana = bucket.is_some_and(|b| b.source_domain.starts_with("spl:"));
    let second = postfiat_types::solana_exit::second_release_active(
        &genesis.chain_id,
        &genesis_hash(genesis),
        height,
    );
    let (record, amendment) = if is_solana {
        let released =
            postfiat_types::solana_exit::release_height(&genesis.chain_id, &genesis_hash(genesis));
        let (isolated, amendment) =
            postfiat_types::solana_exit::active(governance, height).map_err(|e| inactive(&e))?;
        if amendment.chain_id != genesis.chain_id
            || amendment.genesis_hash != genesis_hash(genesis)
            || released.is_none_or(|h| h > isolated.authorized_height)
            || !bucket.is_some_and(|b| {
                postfiat_types::solana_exit::custody(&genesis.chain_id).matches(b, second)
            })
        {
            return Err(deny("Solana source bucket has no active exit route".into()));
        }
        (isolated, amendment)
    } else if let Some(b) = bucket {
        let record = governance
            .authorized_vault_bridge_route_profile(family, &b.policy_hash)
            .map_err(route_error)?;
        if record.profile.source_domain() != b.source_domain {
            return Err(deny("Ethereum series route source domain mismatch".into()));
        }
        if height < record.authorized_height
            || height >= record.profile.expires_at_height
            || governance
                .vault_bridge_route_authority_activation_height()
                .is_none_or(|h| height < h)
        {
            return Err(inactive(
                "Ethereum series has no authorized route at this height",
            ));
        }
        let amendment = governance
            .amendments
            .iter()
            .find(|a| a.amendment_id == record.governance_amendment_id)
            .ok_or_else(|| deny("Ethereum series has no route amendment".into()))?;
        (record, amendment)
    } else {
        let record = governance
            .active_vault_bridge_route_profile(family, height)
            .map_err(route_error)?;
        (
            record,
            governance
                .active_vault_bridge_route_amendment(&record.profile, height)
                .map_err(deny)?,
        )
    };
    record
        .validate()
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    let route = &record.profile;
    let nav_asset = ledger.nav_asset(family).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "missing NAV asset `{}` for governed vault bridge route",
                asset_id
            ),
        )
    })?;
    let profile = ledger
        .nav_proof_profile(&nav_asset.proof_profile)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "missing NAV proof profile `{}` for governed vault bridge route",
                    nav_asset.proof_profile
                ),
            )
        })?;
    let profile = if !is_solana && bucket.is_some() {
        let mut candidates = ledger.nav_proof_profiles.iter().filter(|p| {
            (p.registered_by == nav_asset.issuer || p.registered_by == nav_asset.reserve_operator)
                && crate::execution_actions::validate_route_nav_profile(
                    route,
                    &record.profile_hash,
                    p,
                )
                .is_ok()
        });
        let first = candidates
            .next()
            .ok_or_else(|| deny("Ethereum series has no matching NAV proof profile".into()))?;
        if candidates.next().is_some() {
            if crate::execution_actions::validate_route_nav_profile(
                route,
                &record.profile_hash,
                profile,
            )
            .is_err()
            {
                return Err(deny(
                    "Ethereum series has ambiguous NAV proof profiles".into(),
                ));
            }
            profile
        } else {
            first
        }
    } else {
        if !is_solana {
            validate_vault_bridge_route_profile_against_ledger(ledger, route, &record.profile_hash)
                .map_err(deny)?;
        }
        profile
    };
    let beacon_finality_anchor = VaultBridgeRouteReport::select_beacon_anchor(
        &ledger.beacon_finality_states,
        &record.profile_hash,
        u64::from(route.route_epoch),
    )?;
    let policy_hash = if profile.vault_bridge_route_policy_hash.is_empty() {
        &profile.valuation_policy_hash
    } else {
        &profile.vault_bridge_route_policy_hash
    };
    let (nav, trust_class) = if is_solana {
        let bucket = bucket.ok_or_else(|| deny("Solana source bucket is missing".into()))?;
        let accounting = postfiat_execution::SolanaExitAccounting::read(
            &genesis.chain_id,
            ledger,
            orchard_balances,
            second,
        )
        .map_err(|(_, message)| io::Error::new(io::ErrorKind::InvalidData, message))?;
        // The reported bucket's own series, for any covered bucket of the custody.
        let claims = accounting
            .bucket(&bucket.bucket_id)
            .ok_or_else(|| deny("Solana source bucket is not covered".into()))?;
        (
            VaultBridgeNavReport::SolanaExit {
                family_nav_profile: FamilyNavProfileReport {
                    id: profile.profile_id.clone(),
                    source_class: profile.source_class.clone(),
                    verifier_kind: profile.verifier_kind.clone(),
                    policy_hash: policy_hash.clone(),
                },
                source_backing: SolanaSourceBackingReport {
                    series_supply_atoms: claims.supply,
                    outstanding_vault_bridge_atoms: claims.outstanding,
                    revision: route.route_epoch,
                    bucket_id: bucket.bucket_id.clone(),
                    policy_hash: bucket.policy_hash.clone(),
                },
            },
            postfiat_types::solana_exit::SETTLEMENT_TRUST_CLASS,
        )
    } else {
        (
            VaultBridgeNavReport::Route {
                nav_profile_id: profile.profile_id.clone(),
                nav_profile_source_class: profile.source_class.clone(),
                nav_profile_verifier_kind: profile.verifier_kind.clone(),
                nav_profile_policy_hash: policy_hash.clone(),
            },
            route.route_trust_class(),
        )
    };
    Ok(VaultBridgeRouteReport {
        beacon_finality_anchor,
        burns_open: is_solana.then(|| {
            postfiat_types::solana_exit::open_height(governance).is_some_and(|h| h <= height)
        }),
        // Second-release rules only; absent, the first release's rules apply (revision 8
        // only, every decision unanimous, no minimum), as the first release reports them.
        min_withdrawal_atoms: (is_solana && second)
            .then(|| postfiat_types::solana_exit::min_withdrawal_atoms(governance)),
        closed_since_registration: (is_solana && second)
            .then(|| postfiat_types::solana_exit::closed_since_registration(governance)),
        covered_bucket_ids: (is_solana && second).then(|| {
            ledger
                .vault_bridge_bucket_states
                .iter()
                .filter(|b| {
                    postfiat_types::solana_exit::custody(&genesis.chain_id).matches(b, true)
                })
                .map(|b| b.bucket_id.clone())
                .collect()
        }),
        decision_signatures: (is_solana && second)
            .then(|| solana_exit_decision_signatures(genesis, governance))
            .transpose()?,
        schema: "postfiat.vault_bridge.route_report.v1".to_string(),
        chain_id: genesis.chain_id.clone(),
        genesis_hash: genesis_hash(genesis),
        current_height: height,
        profile: route.clone(),
        profile_hash: record.profile_hash.clone(),
        route_binding: vault_bridge_route_binding(&record.profile_hash, record.profile.route_epoch)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
        governance_amendment_id: amendment.amendment_id.clone(),
        governance_activation_height: amendment.activation_height,
        governance_route_epoch: amendment.value,
        nav,
        route_trust_class: trust_class.to_string(),
        live_value_enabled: route.live_value_enabled(),
        active: true,
    })
}

/// Signatures each Solana exit decision needs now under the second release.
fn solana_exit_decision_signatures(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> io::Result<std::collections::BTreeMap<String, usize>> {
    use postfiat_types::solana_exit::{
        required_quorum, CLOSE, MIN_WITHDRAWAL, OPEN, PAID, REFUND, RETIRE,
    };
    let n = active_validator_ids(governance)?.len();
    let reopening = postfiat_types::solana_exit::closed_since_registration(governance);
    Ok([
        ("open", OPEN),
        ("close", CLOSE),
        ("paid", PAID),
        ("min_withdrawal", MIN_WITHDRAWAL),
        ("refund", REFUND),
        ("retire", RETIRE),
    ]
    .into_iter()
    .map(|(name, kind)| {
        let count = genesis
            .validator_profile
            .as_ref()
            .filter(|_| genesis.chain_id == postfiat_types::solana_exit::TESTNET_CHAIN)
            .map_or_else(
                || required_quorum(kind, reopening, n, true),
                |p| usize::from(p.governance_threshold),
            );
        (name.to_string(), count)
    })
    .collect())
}

include!("b23_facility_queries.rs");

pub fn navcoin_bridge_routes(
    options: NavcoinBridgeRoutesOptions,
) -> io::Result<NavcoinBridgeRoutesReadReport> {
    let store = NodeStore::new(&options.data_dir);
    match store.read_ledger() {
        Ok(ledger) => Ok(b23_routes_read_report(
            pftl_uniswap_consensus_routes_status(&ledger)?,
            Some(&ledger),
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
            pftl_uniswap_bridge_routes_status(&ledgers)
                .map(|report| b23_routes_read_report(report, None))
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
        Err(error) => Err(error),
    }
}

pub fn navcoin_bridge_packet(
    options: NavcoinBridgePacketOptions,
) -> io::Result<PftlUniswapPacketStatusReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let store = NodeStore::new(&options.data_dir);
    match store.read_ledger() {
        Ok(ledger) => {
            let route = ledger
                .pftl_uniswap_route(&options.route_id)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "missing consensus PFTL-Uniswap route `{}`",
                            options.route_id
                        ),
                    )
                })?;
            pftl_uniswap_consensus_packet_status(route, &options.packet_hash)
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
            let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
            pftl_uniswap_bridge_packet_status(ledger, &options.packet_hash)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
        Err(error) => Err(error),
    }
}

pub fn navcoin_bridge_claims(
    options: NavcoinBridgeClaimsOptions,
) -> io::Result<PftlUniswapClaimsStatusReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
    pftl_uniswap_bridge_claims_status(
        ledger,
        options.limit.unwrap_or(PFTL_UNISWAP_STATUS_MAX_ROWS),
        options.include_terminal,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

pub fn navcoin_bridge_supply_status(
    options: NavcoinBridgeSupplyStatusOptions,
) -> io::Result<NavcoinBridgeSupplyReadReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let store = NodeStore::new(&options.data_dir);
    match store.read_ledger() {
        Ok(ledger) => {
            let route = ledger
                .pftl_uniswap_route(&options.route_id)
                .ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotFound,
                        format!(
                            "missing consensus PFTL-Uniswap route `{}`",
                            options.route_id
                        ),
                    )
                })?;
            let (vault_safety_activation, strict_valuation_scale) = match store.read_governance() {
                Ok(governance) => {
                    let genesis = match store.read_genesis() {
                        Ok(genesis) => Some(genesis),
                        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                        Err(error) => return Err(error),
                    };
                    let valuation_activation = genesis
                        .as_ref()
                        .and_then(|g| g.navcoin_valuation_scale_v1_activation_height)
                        .or_else(|| governance.navcoin_valuation_scale_v1_activation_height());
                    let strict_scale = match (valuation_activation, genesis.as_ref()) {
                        (Some(activation), Some(genesis)) if activation > 0 => {
                            match read_chain_tip_or_reconstruct_for_genesis(&store, genesis) {
                                Ok(tip) => tip.height.saturating_add(1) >= activation,
                                Err(_) => false,
                            }
                        }
                        _ => false,
                    };
                    (
                        governance.navcoin_vault_safety_v1_activation_height(),
                        strict_scale,
                    )
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => (None, false),
                Err(error) => return Err(error),
            };
            Ok(NavcoinBridgeSupplyReadReport {
                supply: pftl_uniswap_consensus_supply_status(
                    &ledger,
                    route,
                    vault_safety_activation,
                    strict_valuation_scale,
                )?,
                spread_recipient: b23_route_spread_recipient(route),
                funding_sequence: b23_route_funding_sequence(route),
            })
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
            let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
            pftl_uniswap_bridge_supply_status(ledger)
                .map(|supply| NavcoinBridgeSupplyReadReport {
                    supply,
                    spread_recipient: None,
                    funding_sequence: None,
                })
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
        }
        Err(error) => Err(error),
    }
}

fn pftl_uniswap_consensus_routes_status(
    ledger: &LedgerState,
) -> io::Result<PftlUniswapRoutesStatusReport> {
    if ledger.pftl_uniswap_routes.len() > PFTL_UNISWAP_STATUS_MAX_ROWS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-Uniswap consensus route status request exceeds the status row limit",
        ));
    }
    let mut routes = ledger
        .pftl_uniswap_routes
        .iter()
        .map(|route| pftl_uniswap_consensus_route_status_row(ledger, route))
        .collect::<io::Result<Vec<_>>>()?;
    routes.sort_by(|left, right| left.route_id.cmp(&right.route_id));
    Ok(PftlUniswapRoutesStatusReport {
        schema: "postfiat-pftl-uniswap-routes-status-v2".to_string(),
        route_count: routes.len() as u64,
        routes,
    })
}

fn pftl_uniswap_consensus_route_status_row(
    ledger: &LedgerState,
    route: &PftlUniswapConsensusRouteState,
) -> io::Result<PftlUniswapRouteStatusRow> {
    route
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let capped_exposure_atoms = if route.v2.is_some() {
        route
            .ethereum_spendable_supply_atoms
            .checked_add(route.outstanding_bridge_claims_atoms)
    } else {
        Some(route.authorized_valid_supply_atoms)
    }
    .ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-Uniswap consensus route exposure overflow",
        )
    })?;
    let supply_cap_remaining_atoms = route
        .route_supply_cap_atoms
        .checked_sub(capped_exposure_atoms)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PFTL-Uniswap consensus route exposure exceeds route cap",
            )
        })?;
    let outstanding_export_packet_count = route
        .export_packets
        .values()
        .filter(|packet| packet.status == PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED)
        .count() as u64;
    let consumed_export_packet_count = route
        .export_packets
        .values()
        .filter(|packet| packet.status == PFTL_UNISWAP_EXPORT_STATUS_DESTINATION_CONSUMED)
        .count() as u64;
    let refunded_export_packet_count = route
        .export_packets
        .values()
        .filter(|packet| packet.status == PFTL_UNISWAP_EXPORT_STATUS_SOURCE_REFUNDED)
        .count() as u64;
    let imported_return_burn_count = route
        .return_imports
        .values()
        .filter(|import| import.status == PFTL_UNISWAP_RETURN_STATUS_IMPORTED)
        .count() as u64;
    let native_asset = ledger.asset_definition(&route.native_nav_asset_id);
    let settlement_asset = ledger.asset_definition(&route.settlement_asset_id);
    // Execution treats the newest governed committee as the active one (see
    // `pftl_uniswap_route_bridge_policy_update` in postfiat-execution).
    let authority_epoch = route
        .ethereum_verification_policy
        .as_ref()
        .map(|policy| policy.authority_epoch);
    let active_committee_epoch = ledger
        .fastswap_committees
        .last()
        .map(|committee| committee.domain.committee_epoch);
    let (authority_committee_current, authority_committee_unknown_reason) =
        postfiat_bridge::route_authority_committee_current(authority_epoch, active_committee_epoch);
    Ok(PftlUniswapRouteStatusRow {
        route_id: route.route_id.clone(),
        route_family: route.route_family.clone(),
        route_config_digest: route.route_config_digest.clone(),
        route_trust_class: route.route_trust_class.clone(),
        movement_model: "burn_mint".to_string(),
        refund_model: if route.native_only() {
            "no_export".to_string()
        } else if route.route_trust_class == postfiat_bridge::ROUTE_TRUST_CLASS_BFT_CHECKPOINT {
            "checkpoint_verified".to_string()
        } else {
            "operator_attested_non_consumption".to_string()
        },
        live_value_enabled: route.live_value_enabled,
        route_live: !route.paused
            && route.live_value_enabled
            && route.route_trust_class != ROUTE_TRUST_CLASS_DISABLED,
        paused: route.paused,
        native_nav_asset_id: route.native_nav_asset_id.clone(),
        native_nav_asset_code: native_asset.map(|asset| asset.code.clone()),
        native_nav_asset_display_name: native_asset.map(|asset| asset.display_name.clone()),
        native_nav_asset_precision: native_asset.map(|asset| asset.precision),
        settlement_asset_id: route.settlement_asset_id.clone(),
        settlement_asset_code: settlement_asset.map(|asset| asset.code.clone()),
        settlement_asset_display_name: settlement_asset.map(|asset| asset.display_name.clone()),
        settlement_asset_precision: settlement_asset.map(|asset| asset.precision),
        wrapped_navcoin_token: route.wrapped_navcoin_token.clone(),
        handoff_controller: route.handoff_controller.clone(),
        settlement_adapter: route.settlement_adapter.clone(),
        ethereum_chain_id: route.ethereum_chain_id,
        latest_finalized_nav_epoch: route.latest_finalized_nav_epoch,
        route_supply_cap_atoms: route.route_supply_cap_atoms,
        packet_notional_cap_atoms: route.packet_notional_cap_atoms,
        authorized_valid_supply_atoms: route.authorized_valid_supply_atoms,
        supply_cap_remaining_atoms,
        outstanding_bridge_claims_atoms: route.outstanding_bridge_claims_atoms,
        pending_return_import_claims_atoms: route.pending_return_import_claims_atoms,
        primary_subscription_count: route.primary_subscription_nonces.len() as u64,
        export_packet_count: route.export_packets.len() as u64,
        outstanding_export_packet_count,
        consumed_export_packet_count,
        refunded_export_packet_count,
        return_burn_count: route.return_imports.len() as u64,
        pending_return_burn_count: 0,
        imported_return_burn_count,
        ledger_hash: pftl_uniswap_route_state_hash(route),
        authority_epoch,
        authority_committee_current,
        authority_committee_unknown_reason,
    })
}

fn pftl_uniswap_consensus_packet_status(
    route: &PftlUniswapConsensusRouteState,
    packet_hash: &str,
) -> io::Result<PftlUniswapPacketStatusReport> {
    route
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    validate_lower_hex_len("navcoin_bridge_packet.packet_hash", packet_hash, 96)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let packet = route.export_packets.get(packet_hash).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "PFTL-to-Uniswap bridge packet hash is unknown",
        )
    })?;
    Ok(PftlUniswapPacketStatusReport {
        schema: "postfiat-pftl-uniswap-packet-status-v1".to_string(),
        route_id: route.route_id.clone(),
        route_config_digest: route.route_config_digest.clone(),
        packet_hash: packet_hash.to_string(),
        packet: pftl_uniswap_consensus_export_packet_status_row(packet_hash, packet)?,
        ledger_hash: pftl_uniswap_route_state_hash(route),
    })
}

fn pftl_uniswap_consensus_export_packet_status_row(
    packet_hash: &str,
    packet: &PftlUniswapConsensusExportPacket,
) -> io::Result<PftlUniswapExportPacketStatusRow> {
    let (status, claim_class) = match packet.status.as_str() {
        PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED => (
            PftlUniswapExportPacketStatus::SourceDebited,
            "outstanding_bridge_claim",
        ),
        PFTL_UNISWAP_EXPORT_STATUS_DESTINATION_CONSUMED => (
            PftlUniswapExportPacketStatus::DestinationConsumed,
            "destination_consumed",
        ),
        PFTL_UNISWAP_EXPORT_STATUS_SOURCE_REFUNDED => (
            PftlUniswapExportPacketStatus::SourceRefunded,
            "source_refunded",
        ),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unsupported pftl_uniswap export packet status",
            ));
        }
    };
    Ok(PftlUniswapExportPacketStatusRow {
        packet_hash: packet_hash.to_string(),
        nonce: packet.nonce.clone(),
        source_wallet: packet.source_wallet.clone(),
        ethereum_recipient: packet.ethereum_recipient.clone(),
        amount_atoms: packet.amount_atoms,
        settlement_value_atoms: packet.settlement_value_atoms,
        reservation_id: packet.reservation_id.clone(),
        source_height: packet.source_height,
        destination_deadline_seconds: packet.destination_deadline_seconds,
        refund_not_before_height: packet.refund_not_before_height,
        status,
        claim_class: claim_class.to_string(),
    })
}

fn pftl_uniswap_consensus_supply_status(
    ledger: &LedgerState,
    route: &PftlUniswapConsensusRouteState,
    navcoin_vault_safety_v1_activation_height: Option<u64>,
    strict_valuation_scale: bool,
) -> io::Result<PftlUniswapSupplyStatusReport> {
    route
        .validate()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let live_supply_sum_atoms = route
        .pftl_spendable_supply_atoms
        .checked_add(route.ethereum_spendable_supply_atoms)
        .and_then(|value| value.checked_add(route.other_registered_venue_supply_atoms))
        .and_then(|value| value.checked_add(route.outstanding_bridge_claims_atoms))
        .and_then(|value| value.checked_add(route.pending_return_import_claims_atoms))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PFTL-Uniswap consensus route live supply sum overflow",
            )
        })?;
    let capped_exposure_atoms = if route.v2.is_some() {
        route
            .ethereum_spendable_supply_atoms
            .checked_add(route.outstanding_bridge_claims_atoms)
    } else {
        Some(route.authorized_valid_supply_atoms)
    }
    .ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-Uniswap consensus route exposure overflow",
        )
    })?;
    let supply_cap_remaining_atoms = route
        .route_supply_cap_atoms
        .checked_sub(capped_exposure_atoms)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "PFTL-Uniswap consensus route exposure exceeds route cap",
            )
        })?;
    let native_spendable_balance_sum_atoms = route
        .native_spendable_balances_atoms
        .values()
        .try_fold(0u64, |sum, amount| {
            sum.checked_add(*amount).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "PFTL-Uniswap native spendable balance sum overflow",
                )
            })
        })?;
    let native_spendable_balance_count = route.native_spendable_balances_atoms.len();
    let source_debited_export_packet_count = route
        .export_packets
        .values()
        .filter(|packet| packet.status == PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED)
        .count() as u64;
    let source_debited_export_packet_atoms = route
        .export_packets
        .values()
        .filter(|packet| packet.status == PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED)
        .try_fold(0_u64, |sum, packet| {
            sum.checked_add(packet.amount_atoms).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "PFTL-Uniswap source-debited packet sum overflow",
                )
            })
        })?;
    if source_debited_export_packet_atoms != route.outstanding_bridge_claims_atoms {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-Uniswap source-debited packet sum does not match outstanding claims",
        ));
    }
    let available_return_import_atoms = if route.paused || !route.live_value_enabled {
        0
    } else {
        route.ethereum_spendable_supply_atoms
    };
    let mut native_spendable_balances = route
        .native_spendable_balances_atoms
        .iter()
        .take(PFTL_UNISWAP_STATUS_MAX_ROWS)
        .map(|(wallet, amount_atoms)| PftlUniswapNativeBalanceRow {
            wallet: wallet.clone(),
            amount_atoms: *amount_atoms,
        })
        .collect::<Vec<_>>();
    native_spendable_balances.sort_by(|left, right| left.wallet.cmp(&right.wallet));
    let v2 = route.v2.as_ref();
    let active_reservation_atoms = v2.map(|state| {
        state
            .active_reservations
            .values()
            .fold(0_u64, |sum, reservation| {
                sum.saturating_add(reservation.mint_amount_atoms)
            })
    });
    let export_entitlement_atoms = v2.map(|state| {
        state
            .export_entitlements
            .values()
            .fold(0_u64, |sum, entitlement| {
                sum.saturating_add(entitlement.remaining_amount_atoms)
            })
    });
    let committed_wrapped_exposure_atoms = v2.map(|_| {
        capped_exposure_atoms
            .saturating_add(active_reservation_atoms.unwrap_or_default())
            .saturating_add(export_entitlement_atoms.unwrap_or_default())
    });
    let available_export_capacity_atoms = v2.map(|_| {
        if route.native_only() || route.paused || !route.live_value_enabled {
            0
        } else {
            route
                .route_supply_cap_atoms
                .saturating_sub(committed_wrapped_exposure_atoms.unwrap_or_default())
        }
    });
    let issue_capacity_remaining_atoms = v2.map(|state| {
        state
            .primary_market_policy
            .issue_capacity_atoms
            .saturating_sub(state.issue_capacity_used_atoms)
            .saturating_sub(active_reservation_atoms.unwrap_or_default())
    });
    let redeem_capacity_remaining_atoms = v2.map(|state| {
        state
            .primary_market_policy
            .redeem_capacity_atoms
            .saturating_sub(state.redeem_capacity_used_atoms)
    });
    let reserve_backed_nav_atoms = v2
        .map(|state| {
            pftl_uniswap_reserve_backed_nav_atoms(
                ledger,
                route,
                state.primary_market_policy.max_order_atoms,
                strict_valuation_scale,
            )
        })
        .transpose()?;
    let available_issue_atoms = v2.map(|state| {
        issue_capacity_remaining_atoms
            .unwrap_or_default()
            .min(
                if route.native_only() && !route.paused && route.live_value_enabled {
                    route.route_supply_cap_atoms
                } else {
                    available_export_capacity_atoms.unwrap_or_default()
                },
            )
            .min(state.primary_market_policy.max_order_atoms)
    });
    let available_redeem_atoms = v2.map(|state| {
        redeem_capacity_remaining_atoms
            .unwrap_or_default()
            .min(state.primary_market_policy.max_order_atoms)
            .min(route.pftl_spendable_supply_atoms)
            .min(
                if route.native_only() && route.settlement_reserve_atoms > 0 {
                    route.pftl_spendable_supply_atoms
                } else {
                    reserve_backed_nav_atoms.unwrap_or_default()
                },
            )
    });
    Ok(PftlUniswapSupplyStatusReport {
        source_settlement_custody: ledger
            .pftl_uniswap_source_custody
            .iter()
            .filter(|row| row.route_id == route.route_id)
            .cloned()
            .collect(),
        schema: if v2.is_some() {
            "postfiat-pftl-uniswap-supply-status-v2".to_string()
        } else {
            "postfiat-pftl-uniswap-supply-status-v1".to_string()
        },
        route_id: route.route_id.clone(),
        route_config_digest: route.route_config_digest.clone(),
        route_trust_class: route.route_trust_class.clone(),
        native_nav_asset_id: route.native_nav_asset_id.clone(),
        settlement_asset_id: route.settlement_asset_id.clone(),
        handoff_controller: route.handoff_controller.clone(),
        wrapped_navcoin_token: route.wrapped_navcoin_token.clone(),
        ethereum_chain_id: route.ethereum_chain_id,
        live_value_enabled: route.live_value_enabled,
        paused: route.paused,
        native_spendable_balances,
        native_spendable_balance_count: native_spendable_balance_count as u64,
        native_spendable_balance_limit: PFTL_UNISWAP_STATUS_MAX_ROWS as u64,
        native_spendable_balances_truncated: native_spendable_balance_count
            > PFTL_UNISWAP_STATUS_MAX_ROWS,
        native_spendable_balance_sum_atoms,
        authorized_valid_supply_atoms: route.authorized_valid_supply_atoms,
        pftl_spendable_supply_atoms: route.pftl_spendable_supply_atoms,
        ethereum_spendable_supply_atoms: route.ethereum_spendable_supply_atoms,
        other_registered_venue_supply_atoms: route.other_registered_venue_supply_atoms,
        outstanding_bridge_claims_atoms: route.outstanding_bridge_claims_atoms,
        pending_return_import_claims_atoms: route.pending_return_import_claims_atoms,
        source_debited_export_packet_count,
        source_debited_export_packet_atoms,
        available_return_import_atoms,
        live_supply_sum_atoms,
        route_supply_cap_atoms: route.route_supply_cap_atoms,
        supply_cap_remaining_atoms,
        packet_notional_cap_atoms: route.packet_notional_cap_atoms,
        settlement_reserve_atoms: route.settlement_reserve_atoms,
        route_schema_version: v2.map(|state| state.route_schema_version),
        route_epoch: v2.map(|state| state.route_epoch),
        outbound_verification_class: v2.map(|state| state.outbound_verification_class.clone()),
        return_verification_class: v2.map(|state| state.return_verification_class.clone()),
        policy_hash: v2.map(|state| state.primary_market_policy.policy_hash.clone()),
        policy_epoch: v2.map(|state| state.primary_market_policy.policy_epoch),
        issue_multiplier_bps: v2.map(|state| state.primary_market_policy.issue_multiplier_bps),
        redeem_multiplier_bps: v2.map(|state| state.primary_market_policy.redeem_multiplier_bps),
        max_order_atoms: v2.map(|state| state.primary_market_policy.max_order_atoms),
        min_order_atoms: v2.map(|state| state.primary_market_policy.min_order_atoms),
        policy_valid_from_height: v2.map(|state| state.primary_market_policy.valid_from_height),
        policy_expires_at_height: v2.map(|state| state.primary_market_policy.expires_at_height),
        native_price_valid_through: postfiat_execution::native_price_valid_through(ledger, route),
        max_nav_age_blocks: v2.map(|state| state.primary_market_policy.max_nav_age_blocks),
        pricing_nav_epoch: v2.map(|state| state.primary_market_policy.pricing_nav_epoch),
        pricing_reserve_packet_hash: v2.map(|state| {
            state
                .primary_market_policy
                .pricing_reserve_packet_hash
                .clone()
        }),
        issue_capacity_remaining_atoms,
        redeem_capacity_remaining_atoms,
        non_nav_spread_atoms: v2.map(|state| state.non_nav_spread_atoms),
        active_reservation_count: v2.map(|state| state.active_reservations.len() as u64),
        active_reservation_atoms,
        export_entitlement_count: v2.map(|state| state.export_entitlements.len() as u64),
        export_entitlement_atoms,
        wrapped_exposure_atoms: v2.map(|_| capped_exposure_atoms),
        committed_wrapped_exposure_atoms,
        available_export_capacity_atoms,
        available_issue_atoms,
        available_redeem_atoms,
        reserve_backed_redeem_atoms: reserve_backed_nav_atoms,
        navcoin_vault_safety_v1_activation_height,
        invariant_holds: live_supply_sum_atoms == route.authorized_valid_supply_atoms,
        ledger_hash: pftl_uniswap_route_state_hash(route),
    })
}

fn pftl_uniswap_reserve_backed_nav_atoms(
    ledger: &LedgerState,
    route: &PftlUniswapConsensusRouteState,
    maximum_atoms: u64,
    strict_valuation_scale: bool,
) -> io::Result<u64> {
    let native_definition = ledger
        .asset_definition(&route.native_nav_asset_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing native NAV asset"))?;
    let settlement_definition = ledger
        .asset_definition(&route.settlement_asset_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing settlement asset"))?;
    let native_nav = ledger
        .nav_asset(&route.native_nav_asset_id)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "missing native NAV state"))?;
    let settlement_nav = ledger
        .nav_asset(&route.settlement_asset_id)
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "missing settlement NAV state")
        })?;
    let required = |amount_atoms| {
        required_vault_bridge_settlement_atoms_with_mode(
            amount_atoms,
            native_definition.precision,
            native_nav.nav_per_unit,
            &native_nav.valuation_unit,
            &settlement_nav.valuation_unit,
            settlement_definition.precision,
            strict_valuation_scale,
        )
        .map_err(|(_, message)| io::Error::new(io::ErrorKind::InvalidData, message))
    };
    let mut low = 0_u64;
    let mut high = maximum_atoms;
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if required(middle)? <= route.settlement_reserve_atoms {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    Ok(low)
}

pub fn navcoin_bridge_receipt_replay(
    options: NavcoinBridgeReceiptReplayOptions,
) -> io::Result<NavcoinBridgeReceiptReplayReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    let final_ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
    let initial_ledger = pftl_uniswap_initial_ledger_for_receipt_replay(final_ledger);
    let initial_ledger_hash = pftl_uniswap_bridge_ledger_hash(&initial_ledger)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let final_ledger_hash = pftl_uniswap_bridge_ledger_hash(final_ledger)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let receipts = read_pftl_uniswap_bridge_receipts(&options.data_dir)?;
    let route_receipts = receipts
        .into_iter()
        .filter(|receipt| receipt.route_id == options.route_id)
        .collect::<Vec<_>>();
    let (receipt_root, status, replay) = if route_receipts.is_empty() {
        if initial_ledger != *final_ledger {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PFTL-to-Uniswap route has no receipts but current ledger is not the deterministic initial ledger",
            ));
        }
        (None, "empty_clean".to_string(), None)
    } else {
        let replay = pftl_uniswap_verify_transition_receipt_replay(
            &initial_ledger,
            &route_receipts,
            final_ledger,
        )
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        (
            Some(replay.receipt_root.clone()),
            "verified".to_string(),
            Some(replay),
        )
    };
    Ok(NavcoinBridgeReceiptReplayReport {
        schema: "postfiat-navcoin-bridge-receipt-replay-v1".to_string(),
        route_id: options.route_id,
        route_config_digest: final_ledger.route_config_digest.clone(),
        initial_ledger_hash,
        final_ledger_hash,
        receipt_root,
        receipt_count: route_receipts.len() as u64,
        ledger_file: options
            .data_dir
            .join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE)
            .display()
            .to_string(),
        receipt_file: options
            .data_dir
            .join(PFTL_UNISWAP_BRIDGE_RECEIPTS_FILE)
            .display()
            .to_string(),
        status,
        replay,
    })
}

pub fn navcoin_bridge_route_init(
    options: NavcoinBridgeRouteInitOptions,
) -> io::Result<NavcoinBridgeRouteInitReport> {
    if options.ethereum_chain_id == 0
        || options.latest_finalized_nav_epoch == 0
        || options.return_finality_blocks == 0
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "navcoin bridge route init requires nonzero chain id, NAV epoch, and return finality blocks",
        ));
    }
    let config: PftlUniswapRouteConfig =
        read_json_file(&options.config_file, "PFTL-to-Uniswap route config")?;
    let ledger = pftl_uniswap_bridge_ledger_from_config(
        &config,
        options.ethereum_chain_id,
        options.latest_finalized_nav_epoch,
        options.return_finality_blocks,
    )
    .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let mut ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    match ledgers
        .iter()
        .position(|existing| existing.route_id == ledger.route_id)
    {
        Some(index) if options.replace => ledgers[index] = ledger.clone(),
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "PFTL-to-Uniswap bridge route `{}` already exists; pass --replace to overwrite",
                    ledger.route_id
                ),
            ))
        }
        None => ledgers.push(ledger.clone()),
    }
    write_pftl_uniswap_bridge_ledgers(&options.data_dir, &mut ledgers)?;
    let ledger_hash = pftl_uniswap_bridge_ledger_hash(&ledger)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(NavcoinBridgeRouteInitReport {
        schema: "postfiat-navcoin-bridge-route-init-v1".to_string(),
        route_id: ledger.route_id,
        route_config_digest: ledger.route_config_digest,
        ledger_hash,
        ledger_file: options
            .data_dir
            .join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE)
            .display()
            .to_string(),
        route_count: ledgers.len() as u64,
    })
}

pub fn navcoin_bridge_launch_config_template(
    options: NavcoinBridgeLaunchConfigTemplateOptions,
) -> io::Result<NavcoinBridgeLaunchConfigTemplateReport> {
    let route_config: PftlUniswapRouteConfig =
        read_json_file(&options.route_config_file, "PFTL-to-Uniswap route config")?;
    let official_uniswap: PftlUniswapOfficialUniswapV4Deployments = read_json_file(
        &options.official_uniswap_file,
        "official Uniswap v4 deployments",
    )?;
    let route_config_digest = pftl_uniswap_route_config_digest(&route_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    let launch_config = PftlUniswapLaunchConfig {
        schema: "postfiat-pftl-uniswap-launch-config-v1".to_string(),
        route_id: route_config.route_id.clone(),
        route_config_digest: route_config_digest.clone(),
        route_trust_class: route_config.route_trust_class.clone(),
        native_nav_asset_id: route_config.native_nav_asset_id.clone(),
        settlement_asset_id: route_config.settlement_asset_id.clone(),
        wrapped_navcoin_token: route_config.wrapped_navcoin_token.clone(),
        usdc_token: options.usdc_token,
        handoff_controller: route_config.handoff_controller.clone(),
        receipt_verifier: options.receipt_verifier,
        settlement_adapter: route_config.settlement_adapter.clone(),
        official_uniswap,
        uniswap_pool_key_hash: options.uniswap_pool_key_hash,
        uniswap_pool_id: route_config.uniswap_pool_id_or_path.clone(),
        seed: PftlUniswapPoolSeedConfig {
            pricing_nav_epoch: route_config.seed_nav_epoch,
            pricing_reserve_packet_hash: options.pricing_reserve_packet_hash,
            seed_usdc_atoms: route_config.seed_usdc_atoms,
            seed_wrapped_navcoin_atoms: route_config.seed_wrapped_navcoin_atoms,
            nav_price_settlement_atoms_per_nav_atom: options
                .nav_price_settlement_atoms_per_nav_atom,
            tick_lower: options.tick_lower,
            tick_upper: options.tick_upper,
            fee_pips: options.fee_pips,
            lp_recipient: route_config.lp_recipient.clone(),
            position_recipient: options.position_recipient,
            lp_custody_policy: route_config.lp_custody_policy.clone(),
        },
        fork_rehearsal_required: true,
    };
    let launch_config_digest = pftl_uniswap_launch_config_digest(&launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if options.output_file.exists() && !options.overwrite {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "PFTL-to-Uniswap launch config template `{}` already exists; pass --overwrite to replace it",
                options.output_file.display()
            ),
        ));
    }
    vault_bridge_write_json_file(&options.output_file, &launch_config)?;
    Ok(NavcoinBridgeLaunchConfigTemplateReport {
        schema: "postfiat-navcoin-bridge-launch-config-template-v1".to_string(),
        route_id: launch_config.route_id.clone(),
        route_config_digest,
        launch_config_digest,
        output_file: options.output_file.display().to_string(),
        launch_config,
    })
}

pub fn navcoin_bridge_launch_config_init(
    options: NavcoinBridgeLaunchConfigInitOptions,
) -> io::Result<NavcoinBridgeLaunchConfigInitReport> {
    let launch_config: PftlUniswapLaunchConfig =
        read_json_file(&options.launch_config_file, "PFTL-to-Uniswap launch config")?;
    let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &launch_config.route_id)?;
    validate_pftl_uniswap_launch_config_against_ledger(&launch_config, ledger)?;
    let launch_config_digest = pftl_uniswap_launch_config_digest(&launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut launch_configs = read_pftl_uniswap_launch_configs(&options.data_dir)?;
    match launch_configs
        .iter()
        .position(|existing| existing.route_id == launch_config.route_id)
    {
        Some(index) if options.replace => launch_configs[index] = launch_config.clone(),
        Some(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "PFTL-to-Uniswap launch config for route `{}` already exists; pass --replace to overwrite",
                    launch_config.route_id
                ),
            ))
        }
        None => launch_configs.push(launch_config.clone()),
    }
    write_pftl_uniswap_launch_configs(&options.data_dir, &mut launch_configs)?;
    Ok(NavcoinBridgeLaunchConfigInitReport {
        schema: "postfiat-navcoin-bridge-launch-config-init-v1".to_string(),
        route_id: launch_config.route_id,
        route_config_digest: launch_config.route_config_digest,
        launch_config_digest,
        launch_config_file: options
            .data_dir
            .join(PFTL_UNISWAP_LAUNCH_CONFIG_FILE)
            .display()
            .to_string(),
        launch_config_count: launch_configs.len() as u64,
    })
}

pub fn navcoin_bridge_record_fork_rehearsal(
    options: NavcoinBridgeRecordForkRehearsalOptions,
) -> io::Result<NavcoinBridgeForkRehearsalRecordReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let evidence: PftlUniswapForkRehearsalEvidence = read_json_file(
        &options.evidence_file,
        "PFTL-to-Uniswap fork rehearsal evidence",
    )?;
    let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
    let launch_configs = read_pftl_uniswap_launch_configs(&options.data_dir)?;
    let launch_config = pftl_uniswap_launch_config_for_route(&launch_configs, &options.route_id)?;
    validate_pftl_uniswap_launch_config_against_ledger(launch_config, ledger)?;
    validate_pftl_uniswap_fork_rehearsal_evidence(&evidence, launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let evidence_digest = pftl_uniswap_fork_rehearsal_evidence_digest(&evidence, launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let launch_config_digest = pftl_uniswap_launch_config_digest(launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let mut evidences = read_pftl_uniswap_fork_rehearsals(&options.data_dir)?;
    for existing in &evidences {
        if existing.rehearsal_id == evidence.rehearsal_id {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!(
                    "PFTL-to-Uniswap fork rehearsal `{}` already exists",
                    evidence.rehearsal_id
                ),
            ));
        }
        if existing.route_config_digest == launch_config.route_config_digest {
            let existing_digest =
                pftl_uniswap_fork_rehearsal_evidence_digest(existing, launch_config)
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            if existing_digest == evidence_digest {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!(
                        "PFTL-to-Uniswap fork rehearsal digest `{evidence_digest}` already exists"
                    ),
                ));
            }
        }
    }
    evidences.push(evidence.clone());
    write_pftl_uniswap_fork_rehearsals(&options.data_dir, &mut evidences)?;
    Ok(NavcoinBridgeForkRehearsalRecordReport {
        schema: "postfiat-navcoin-bridge-fork-rehearsal-record-v1".to_string(),
        route_id: options.route_id,
        route_config_digest: launch_config.route_config_digest.clone(),
        launch_config_digest,
        rehearsal_id: evidence.rehearsal_id,
        rehearsal_evidence_digest: evidence_digest,
        evidence_file: options
            .data_dir
            .join(PFTL_UNISWAP_FORK_REHEARSAL_FILE)
            .display()
            .to_string(),
        evidence_count: evidences.len() as u64,
    })
}

pub fn navcoin_bridge_packet_preflight(
    options: NavcoinBridgePacketPreflightOptions,
) -> io::Result<NavcoinBridgePacketPreflightReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let packet: PftlUniswapMintAndSwapPacket =
        read_json_file(&options.packet_file, "PFTL-to-Uniswap mint-and-swap packet")?;
    let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
    validate_pftl_uniswap_bridge_ledger(ledger)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let launch_configs = read_pftl_uniswap_launch_configs(&options.data_dir)?;
    let launch_config = pftl_uniswap_launch_config_for_route(&launch_configs, &options.route_id)?;
    validate_pftl_uniswap_launch_config_against_ledger(launch_config, ledger)?;
    validate_pftl_uniswap_packet_against_launch_config(&packet, launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let packet_digest = pftl_uniswap_packet_id(&packet)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let launch_config_digest = pftl_uniswap_launch_config_digest(launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let ledger_hash = pftl_uniswap_bridge_ledger_hash(ledger)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    Ok(NavcoinBridgePacketPreflightReport {
        schema: "postfiat-navcoin-bridge-packet-preflight-v1".to_string(),
        route_id: options.route_id,
        route_config_digest: launch_config.route_config_digest.clone(),
        launch_config_digest,
        packet_digest,
        ledger_hash,
        packet_file: options.packet_file.display().to_string(),
        status: "ready".to_string(),
    })
}

pub fn navcoin_bridge_primary_subscribe(
    options: NavcoinBridgePrimarySubscribeOptions,
) -> io::Result<NavcoinBridgeTransitionApplyReport> {
    let request: PftlUniswapPrimarySubscriptionRequest = read_json_file(
        &options.request_file,
        "PFTL-to-Uniswap primary subscription request",
    )?;
    let route_id = request.route_id.clone();
    pftl_uniswap_apply_transition(&options.data_dir, &route_id, |ledger| {
        pftl_uniswap_apply_primary_subscription_with_receipt(ledger, request)
    })
}

pub fn navcoin_bridge_export_debit(
    options: NavcoinBridgeExportDebitOptions,
) -> io::Result<NavcoinBridgeTransitionApplyReport> {
    let request: PftlUniswapExportDebitRequest = read_json_file(
        &options.request_file,
        "PFTL-to-Uniswap export debit request",
    )?;
    let route_id = request.route_id.clone();
    pftl_uniswap_apply_transition(&options.data_dir, &route_id, |ledger| {
        pftl_uniswap_export_debit_with_receipt(ledger, request)
    })
}

pub fn navcoin_bridge_destination_consume(
    options: NavcoinBridgeDestinationConsumeOptions,
) -> io::Result<NavcoinBridgeTransitionApplyReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let packet_hash = options.packet_hash.clone();
    pftl_uniswap_apply_transition(&options.data_dir, &options.route_id, |ledger| {
        pftl_uniswap_mark_destination_consumed_with_receipt(ledger, &packet_hash)
    })
}

pub fn navcoin_bridge_refund_source(
    options: NavcoinBridgeRefundSourceOptions,
) -> io::Result<NavcoinBridgeTransitionApplyReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let request: PftlUniswapRefundRequest = read_json_file(
        &options.request_file,
        "PFTL-to-Uniswap refund source request",
    )?;
    pftl_uniswap_apply_transition(&options.data_dir, &options.route_id, |ledger| {
        pftl_uniswap_refund_source_with_receipt(ledger, request)
    })
}

pub fn navcoin_bridge_record_return_burn(
    options: NavcoinBridgeRecordReturnBurnOptions,
) -> io::Result<NavcoinBridgeTransitionApplyReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let request: PftlUniswapReturnBurnRequest =
        read_json_file(&options.request_file, "PFTL-to-Uniswap return burn request")?;
    pftl_uniswap_apply_transition(&options.data_dir, &options.route_id, |ledger| {
        pftl_uniswap_record_return_burn_with_receipt(ledger, request)
    })
}

pub fn navcoin_bridge_return_burn_request(
    options: NavcoinBridgeReturnBurnRequestOptions,
) -> io::Result<NavcoinBridgeReturnBurnRequestReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    if options.amount_atoms == 0 || options.burn_height == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "navcoin bridge return burn request requires nonzero amount and burn height",
        ));
    }
    let ledgers = read_pftl_uniswap_bridge_ledgers(&options.data_dir)?;
    let ledger = pftl_uniswap_bridge_ledger_for_route(&ledgers, &options.route_id)?;
    validate_pftl_uniswap_bridge_ledger(ledger)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let finalized_height = options
        .burn_height
        .checked_add(ledger.return_finality_blocks)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "return burn finalized height overflow",
            )
        })?;
    let mut request = PftlUniswapReturnBurnRequest {
        burn_event_hash: "0".repeat(64),
        ethereum_chain_id: ledger.ethereum_chain_id,
        bridge_controller: ledger.handoff_controller.clone(),
        wrapped_navcoin_token: ledger.wrapped_navcoin_token.clone(),
        native_nav_asset_id: ledger.native_nav_asset_id.clone(),
        ethereum_sender: options.ethereum_sender,
        pftl_recipient: options.pftl_recipient,
        amount_atoms: options.amount_atoms,
        return_nonce: options.return_nonce,
        burn_height: options.burn_height,
        finalized_height,
    };
    request.burn_event_hash = pftl_uniswap_return_burn_id(&request)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))?;
    if options.output_file.exists() && !options.overwrite {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!(
                "PFTL-to-Uniswap return burn request `{}` already exists; pass --overwrite to replace it",
                options.output_file.display()
            ),
        ));
    }
    vault_bridge_write_json_file(&options.output_file, &request)?;
    Ok(NavcoinBridgeReturnBurnRequestReport {
        schema: "postfiat-navcoin-bridge-return-burn-request-v1".to_string(),
        route_id: options.route_id,
        burn_event_hash: request.burn_event_hash.clone(),
        output_file: options.output_file.display().to_string(),
        request,
    })
}

pub fn navcoin_bridge_import_return(
    options: NavcoinBridgeImportReturnOptions,
) -> io::Result<NavcoinBridgeTransitionApplyReport> {
    validate_navcoin_bridge_route_id(&options.route_id)?;
    let burn_event_hash = options.burn_event_hash.clone();
    let pftl_recipient = options.pftl_recipient.clone();
    pftl_uniswap_apply_transition(&options.data_dir, &options.route_id, |ledger| {
        pftl_uniswap_import_return_with_receipt(ledger, &burn_event_hash, &pftl_recipient)
    })
}

fn pftl_uniswap_initial_ledger_for_receipt_replay(
    ledger: &PftlUniswapBridgeLedger,
) -> PftlUniswapBridgeLedger {
    PftlUniswapBridgeLedger {
        schema: ledger.schema.clone(),
        route_id: ledger.route_id.clone(),
        route_family: ledger.route_family.clone(),
        route_config_digest: ledger.route_config_digest.clone(),
        route_trust_class: ledger.route_trust_class.clone(),
        native_nav_asset_id: ledger.native_nav_asset_id.clone(),
        settlement_asset_id: ledger.settlement_asset_id.clone(),
        handoff_controller: ledger.handoff_controller.clone(),
        settlement_adapter: ledger.settlement_adapter.clone(),
        wrapped_navcoin_token: ledger.wrapped_navcoin_token.clone(),
        ethereum_chain_id: ledger.ethereum_chain_id,
        route_supply_cap_atoms: ledger.route_supply_cap_atoms,
        packet_notional_cap_atoms: ledger.packet_notional_cap_atoms,
        latest_finalized_nav_epoch: ledger.latest_finalized_nav_epoch,
        return_finality_blocks: ledger.return_finality_blocks,
        authorized_valid_supply_atoms: 0,
        pftl_spendable_supply_atoms: 0,
        native_spendable_balances_atoms: BTreeMap::new(),
        ethereum_spendable_supply_atoms: 0,
        other_registered_venue_supply_atoms: 0,
        outstanding_bridge_claims_atoms: 0,
        pending_return_import_claims_atoms: 0,
        settlement_reserve_atoms: 0,
        primary_subscription_nonces: BTreeMap::new(),
        export_packets: BTreeMap::new(),
        export_nonces: BTreeMap::new(),
        return_burns: BTreeMap::new(),
        paused: false,
    }
}

fn read_pftl_uniswap_bridge_ledgers(data_dir: &Path) -> io::Result<Vec<PftlUniswapBridgeLedger>> {
    let path = data_dir.join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE);
    let ledgers: Vec<PftlUniswapBridgeLedger> =
        match read_json_file(&path, "PFTL-to-Uniswap bridge ledgers") {
            Ok(ledgers) => ledgers,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
    validate_pftl_uniswap_bridge_ledgers(&ledgers)?;
    Ok(ledgers)
}

fn write_pftl_uniswap_bridge_ledgers(
    data_dir: &Path,
    ledgers: &mut Vec<PftlUniswapBridgeLedger>,
) -> io::Result<()> {
    validate_pftl_uniswap_bridge_ledgers(ledgers)?;
    ledgers.sort_by(|left, right| left.route_id.cmp(&right.route_id));
    let path = data_dir.join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE);
    vault_bridge_write_json_file(&path, ledgers)
}

fn read_pftl_uniswap_launch_configs(data_dir: &Path) -> io::Result<Vec<PftlUniswapLaunchConfig>> {
    let path = data_dir.join(PFTL_UNISWAP_LAUNCH_CONFIG_FILE);
    let launch_configs: Vec<PftlUniswapLaunchConfig> =
        match read_json_file(&path, "PFTL-to-Uniswap launch configs") {
            Ok(launch_configs) => launch_configs,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
    validate_pftl_uniswap_launch_configs(&launch_configs)?;
    Ok(launch_configs)
}

fn write_pftl_uniswap_launch_configs(
    data_dir: &Path,
    launch_configs: &mut Vec<PftlUniswapLaunchConfig>,
) -> io::Result<()> {
    validate_pftl_uniswap_launch_configs(launch_configs)?;
    launch_configs.sort_by(|left, right| left.route_id.cmp(&right.route_id));
    let path = data_dir.join(PFTL_UNISWAP_LAUNCH_CONFIG_FILE);
    vault_bridge_write_json_file(&path, launch_configs)
}

fn read_pftl_uniswap_fork_rehearsals(
    data_dir: &Path,
) -> io::Result<Vec<PftlUniswapForkRehearsalEvidence>> {
    let path = data_dir.join(PFTL_UNISWAP_FORK_REHEARSAL_FILE);
    let evidences: Vec<PftlUniswapForkRehearsalEvidence> =
        match read_json_file(&path, "PFTL-to-Uniswap fork rehearsals") {
            Ok(evidences) => evidences,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
    validate_pftl_uniswap_fork_rehearsals(&evidences)?;
    Ok(evidences)
}

fn write_pftl_uniswap_fork_rehearsals(
    data_dir: &Path,
    evidences: &mut Vec<PftlUniswapForkRehearsalEvidence>,
) -> io::Result<()> {
    validate_pftl_uniswap_fork_rehearsals(evidences)?;
    evidences.sort_by(|left, right| left.rehearsal_id.cmp(&right.rehearsal_id));
    let path = data_dir.join(PFTL_UNISWAP_FORK_REHEARSAL_FILE);
    vault_bridge_write_json_file(&path, evidences)
}

fn read_pftl_uniswap_bridge_receipts(
    data_dir: &Path,
) -> io::Result<Vec<PftlUniswapTransitionReceipt>> {
    let path = data_dir.join(PFTL_UNISWAP_BRIDGE_RECEIPTS_FILE);
    let receipts: Vec<PftlUniswapTransitionReceipt> =
        match read_json_file(&path, "PFTL-to-Uniswap bridge receipts") {
            Ok(receipts) => receipts,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
    validate_pftl_uniswap_bridge_receipts(&receipts)?;
    Ok(receipts)
}

fn prepare_pftl_uniswap_bridge_receipt(
    mut receipts: Vec<PftlUniswapTransitionReceipt>,
    receipt: PftlUniswapTransitionReceipt,
) -> io::Result<(String, String)> {
    if receipts.len() >= PFTL_UNISWAP_STATUS_MAX_ROWS.saturating_mul(16) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap bridge receipt file exceeds bounded local history limit",
        ));
    }
    let receipt_hash = pftl_uniswap_transition_receipt_hash(&receipt)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    for existing in &receipts {
        let existing_hash = pftl_uniswap_transition_receipt_hash(existing)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if existing_hash == receipt_hash {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("PFTL-to-Uniswap receipt `{receipt_hash}` already exists"),
            ));
        }
    }
    receipts.push(receipt);
    let json = serde_json::to_string_pretty(&receipts).map_err(invalid_data)?;
    let encoded = format!("{json}\n");
    if encoded.len() > MAX_LOCAL_JSON_FILE_BYTES as usize {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap bridge receipt file exceeds bounded local history limit in bytes",
        ));
    }
    Ok((receipt_hash, encoded))
}

fn validate_pftl_uniswap_bridge_receipts(
    receipts: &[PftlUniswapTransitionReceipt],
) -> io::Result<()> {
    if receipts.len() > PFTL_UNISWAP_STATUS_MAX_ROWS.saturating_mul(16) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap bridge receipt file exceeds bounded local history limit",
        ));
    }
    let mut receipt_hashes = BTreeSet::new();
    for receipt in receipts {
        let receipt_hash = pftl_uniswap_transition_receipt_hash(receipt)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if !receipt_hashes.insert(receipt_hash.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate PFTL-to-Uniswap receipt `{receipt_hash}`"),
            ));
        }
    }
    Ok(())
}

fn pftl_uniswap_apply_transition<T, F>(
    data_dir: &Path,
    route_id: &str,
    mutate: F,
) -> io::Result<NavcoinBridgeTransitionApplyReport>
where
    T: Serialize,
    F: FnOnce(
        &mut PftlUniswapBridgeLedger,
    ) -> Result<(T, PftlUniswapTransitionReceipt), BridgeError>,
{
    validate_navcoin_bridge_route_id(route_id)?;
    let mut ledgers = read_pftl_uniswap_bridge_ledgers(data_dir)?;
    let receipts = read_pftl_uniswap_bridge_receipts(data_dir)?;
    let index = ledgers
        .iter()
        .position(|ledger| ledger.route_id == route_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing PFTL-to-Uniswap bridge route `{route_id}`"),
            )
        })?;
    let (result, receipt, ledger_hash) = {
        let ledger = &mut ledgers[index];
        let (result, receipt) =
            mutate(ledger).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let ledger_hash = pftl_uniswap_bridge_ledger_hash(ledger)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        (result, receipt, ledger_hash)
    };
    let (receipt_hash, receipts_json) =
        prepare_pftl_uniswap_bridge_receipt(receipts, receipt.clone())?;
    let result = serde_json::to_value(result).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("PFTL-to-Uniswap transition result serialization failed: {error}"),
        )
    })?;
    // Reject known-invalid or unreadable prospective history before publishing
    // the local ledger. The two file writes are not a crash-atomic transaction.
    write_pftl_uniswap_bridge_ledgers(data_dir, &mut ledgers)?;
    atomic_write(
        data_dir.join(PFTL_UNISWAP_BRIDGE_RECEIPTS_FILE),
        receipts_json,
    )?;
    Ok(NavcoinBridgeTransitionApplyReport {
        schema: "postfiat-navcoin-bridge-transition-apply-v1".to_string(),
        route_id: route_id.to_string(),
        transition: receipt.transition.clone(),
        ledger_hash,
        receipt_hash,
        ledger_file: data_dir
            .join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE)
            .display()
            .to_string(),
        receipt_file: data_dir
            .join(PFTL_UNISWAP_BRIDGE_RECEIPTS_FILE)
            .display()
            .to_string(),
        receipt,
        result,
    })
}

fn validate_pftl_uniswap_bridge_ledgers(ledgers: &[PftlUniswapBridgeLedger]) -> io::Result<()> {
    if ledgers.len() > PFTL_UNISWAP_STATUS_MAX_ROWS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap bridge ledger file exceeds status row limit",
        ));
    }
    let mut route_ids = BTreeSet::new();
    for ledger in ledgers {
        validate_pftl_uniswap_bridge_ledger(ledger)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if !route_ids.insert(ledger.route_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate PFTL-to-Uniswap bridge route id `{}`",
                    ledger.route_id
                ),
            ));
        }
    }
    Ok(())
}

fn validate_pftl_uniswap_launch_configs(
    launch_configs: &[PftlUniswapLaunchConfig],
) -> io::Result<()> {
    if launch_configs.len() > PFTL_UNISWAP_STATUS_MAX_ROWS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap launch config file exceeds status row limit",
        ));
    }
    let mut route_ids = BTreeSet::new();
    let mut digests = BTreeSet::new();
    for launch_config in launch_configs {
        validate_pftl_uniswap_launch_config(launch_config)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if !route_ids.insert(launch_config.route_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate PFTL-to-Uniswap launch config route id `{}`",
                    launch_config.route_id
                ),
            ));
        }
        let digest = pftl_uniswap_launch_config_digest(launch_config)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        if !digests.insert(digest.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate PFTL-to-Uniswap launch config digest `{digest}`"),
            ));
        }
    }
    Ok(())
}

fn validate_pftl_uniswap_fork_rehearsals(
    evidences: &[PftlUniswapForkRehearsalEvidence],
) -> io::Result<()> {
    if evidences.len() > PFTL_UNISWAP_STATUS_MAX_ROWS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap fork rehearsal file exceeds status row limit",
        ));
    }
    let mut rehearsal_ids = BTreeSet::new();
    for evidence in evidences {
        if evidence.rehearsal_id.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "PFTL-to-Uniswap fork rehearsal id must be nonempty",
            ));
        }
        if !rehearsal_ids.insert(evidence.rehearsal_id.clone()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate PFTL-to-Uniswap fork rehearsal id `{}`",
                    evidence.rehearsal_id
                ),
            ));
        }
    }
    Ok(())
}

fn pftl_uniswap_bridge_ledger_for_route<'a>(
    ledgers: &'a [PftlUniswapBridgeLedger],
    route_id: &str,
) -> io::Result<&'a PftlUniswapBridgeLedger> {
    ledgers
        .iter()
        .find(|ledger| ledger.route_id == route_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing PFTL-to-Uniswap bridge route `{route_id}`"),
            )
        })
}

fn pftl_uniswap_launch_config_for_route<'a>(
    launch_configs: &'a [PftlUniswapLaunchConfig],
    route_id: &str,
) -> io::Result<&'a PftlUniswapLaunchConfig> {
    launch_configs
        .iter()
        .find(|launch_config| launch_config.route_id == route_id)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("missing PFTL-to-Uniswap launch config for route `{route_id}`"),
            )
        })
}

fn validate_pftl_uniswap_launch_config_against_ledger(
    launch_config: &PftlUniswapLaunchConfig,
    ledger: &PftlUniswapBridgeLedger,
) -> io::Result<()> {
    validate_pftl_uniswap_launch_config(launch_config)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if launch_config.route_id != ledger.route_id
        || launch_config.route_config_digest != ledger.route_config_digest
        || launch_config.route_trust_class != ledger.route_trust_class
        || launch_config.native_nav_asset_id != ledger.native_nav_asset_id
        || launch_config.settlement_asset_id != ledger.settlement_asset_id
        || launch_config.wrapped_navcoin_token != ledger.wrapped_navcoin_token
        || launch_config.handoff_controller != ledger.handoff_controller
        || launch_config.settlement_adapter != ledger.settlement_adapter
        || launch_config.official_uniswap.chain_id != ledger.ethereum_chain_id
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PFTL-to-Uniswap launch config does not match persisted bridge ledger route fields",
        ));
    }
    Ok(())
}

fn validate_navcoin_bridge_route_id(route_id: &str) -> io::Result<()> {
    if route_id.is_empty() || route_id.len() > MAX_TEXT_FIELD_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "navcoin bridge route_id must be nonempty bounded text",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod burn6_tests {
    use super::*;
    use postfiat_bridge::PrimarySubscriptionQuoteInput;

    struct Fixture {
        directory: PathBuf,
        ledger: PftlUniswapBridgeLedger,
    }

    impl Fixture {
        fn new(label: &str) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "postfiat-burn6-{label}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .expect("clock")
                    .as_nanos()
            ));
            std::fs::create_dir_all(&directory).expect("fixture directory");
            let config = PftlUniswapRouteConfig {
                schema: "postfiat-pftl-uniswap-route-config-v1".to_string(),
                route_id: "burn6-local-route".to_string(),
                route_family: "primary_pftl_mint".to_string(),
                native_nav_asset_id: "11".repeat(48),
                settlement_asset_id: "22".repeat(48),
                wrapped_navcoin_token: format!("0x{}", "33".repeat(20)),
                handoff_controller: format!("0x{}", "44".repeat(20)),
                settlement_adapter: format!("0x{}", "45".repeat(20)),
                verifier_mode: "controlled_threshold_v1".to_string(),
                route_trust_class: "CONTROLLED".to_string(),
                uniswap_pool_id_or_path: format!("0x{}", "55".repeat(32)),
                router: format!("0x{}", "66".repeat(20)),
                failure_behavior: "refund_unconsumed_pftl_packet".to_string(),
                route_supply_cap_atoms: 1_000_000_000,
                packet_notional_cap_atoms: 100_000_000,
                seed_nav_epoch: 7,
                seed_usdc_atoms: 1_000_000,
                seed_wrapped_navcoin_atoms: 1_000_000,
                lp_recipient: format!("0x{}", "77".repeat(20)),
                lp_custody_policy: "controlled_launch_multisig".to_string(),
            };
            let ledger = pftl_uniswap_bridge_ledger_from_config(&config, 42_161, 7, 64)
                .expect("fixture ledger");
            write_pftl_uniswap_bridge_ledgers(&directory, &mut vec![ledger.clone()])
                .expect("write initial ledger");
            Self { directory, ledger }
        }

        fn request(&self, nonce: usize) -> PftlUniswapPrimarySubscriptionRequest {
            PftlUniswapPrimarySubscriptionRequest {
                route_id: self.ledger.route_id.clone(),
                source_wallet: "pfsourcewallet".to_string(),
                settlement_asset_id: self.ledger.settlement_asset_id.clone(),
                subscription_nonce: format!("{nonce:064x}"),
                quote: PrimarySubscriptionQuoteInput {
                    settlement_value_atoms: 200,
                    nav_price_settlement_atoms_per_nav_atom: 2,
                    pricing_nav_epoch: 7,
                    pricing_reserve_packet_hash: "99".repeat(48),
                },
            }
        }

        fn apply(&self, nonce: usize) -> io::Result<NavcoinBridgeTransitionApplyReport> {
            pftl_uniswap_apply_transition(&self.directory, &self.ledger.route_id, |ledger| {
                pftl_uniswap_apply_primary_subscription_with_receipt(ledger, self.request(nonce))
            })
        }

        fn receipt(&self, nonce: usize) -> PftlUniswapTransitionReceipt {
            pftl_uniswap_apply_primary_subscription_with_receipt(
                &mut self.ledger.clone(),
                self.request(nonce),
            )
            .expect("fixture receipt")
            .1
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.directory);
        }
    }

    #[test]
    fn navcoin_bridge_invalid_history_rejects_without_persisting_subscription() {
        for malformed in [true, false] {
            let fixture = Fixture::new(if malformed { "malformed" } else { "duplicate" });
            let ledger_path = fixture.directory.join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE);
            let receipts_path = fixture.directory.join(PFTL_UNISWAP_BRIDGE_RECEIPTS_FILE);
            let history = if malformed {
                b"[invalid JSON".to_vec()
            } else {
                serde_json::to_vec(&vec![fixture.receipt(1), fixture.receipt(1)])
                    .expect("duplicate receipt JSON")
            };
            std::fs::write(&receipts_path, &history).expect("write invalid history");
            let before = std::fs::read(&ledger_path).expect("before ledger");
            fixture.apply(2).expect_err("invalid history must reject");
            assert!(
                std::fs::read(&ledger_path).unwrap() == before,
                "ledger changed on rejection"
            );
            assert_eq!(std::fs::read(&receipts_path).unwrap(), history);
        }
    }

    #[test]
    fn navcoin_bridge_history_capacity_accepts_last_slot_then_rejects_without_mutation() {
        let fixture = Fixture::new("capacity");
        let row_limit = PFTL_UNISWAP_STATUS_MAX_ROWS.saturating_mul(16);
        // Individually valid, distinct receipts isolate the history admission
        // bound. This is not an archived-chain or chained-replay fixture.
        let sample_bytes = serde_json::to_string_pretty(&vec![fixture.receipt(1)])
            .unwrap()
            .len();
        let count =
            (MAX_LOCAL_JSON_FILE_BYTES as usize / (sample_bytes - 4) + 2).min(row_limit - 1);
        let mut receipts = (1..=count)
            .map(|nonce| fixture.receipt(nonce))
            .collect::<Vec<_>>();
        while serde_json::to_string_pretty(&receipts).unwrap().len() + 1
            > MAX_LOCAL_JSON_FILE_BYTES as usize
        {
            receipts.pop();
        }
        let limit = receipts.len();
        assert!(limit > 1 && limit < row_limit);
        receipts.pop(); // Leave exactly one readable receipt slot.
        let receipts_path = fixture.directory.join(PFTL_UNISWAP_BRIDGE_RECEIPTS_FILE);
        let ledger_path = fixture.directory.join(PFTL_UNISWAP_BRIDGE_LEDGER_FILE);
        vault_bridge_write_json_file(&receipts_path, &receipts).expect("near-full history");
        fixture
            .apply(limit)
            .expect("last slot accepts subscription");
        assert_eq!(
            read_pftl_uniswap_bridge_receipts(&fixture.directory)
                .unwrap()
                .len(),
            limit
        );
        let ledger_before = std::fs::read(&ledger_path).unwrap();
        let receipts_before = std::fs::read(&receipts_path).unwrap();
        let result = fixture.apply(limit + 1);
        assert!(result.is_err(), "oversized history was accepted");
        let error = result.unwrap_err();
        assert!(error.to_string().contains("history limit"), "{error}");
        assert!(
            std::fs::read(&ledger_path).unwrap() == ledger_before,
            "ledger changed on rejection"
        );
        assert!(
            std::fs::read(&receipts_path).unwrap() == receipts_before,
            "history changed on rejection"
        );
    }

    #[test]
    fn navcoin_bridge_prospective_history_enforces_row_limit_before_encoding() {
        let fixture = Fixture::new("row-limit");
        let receipt = fixture.receipt(1);
        let (_, prepared) = prepare_pftl_uniswap_bridge_receipt(Vec::new(), receipt.clone())
            .expect("prepare one receipt");
        let path = fixture.directory.join("existing-writer.json");
        vault_bridge_write_json_file(&path, &vec![receipt.clone()])
            .expect("existing receipt encoding");
        assert_eq!(std::fs::read_to_string(path).unwrap(), prepared);
        // The byte limit normally binds first. Exercise the independent row
        // bound directly, without publishing an unreadable fixture file.
        let receipts = vec![receipt; PFTL_UNISWAP_STATUS_MAX_ROWS.saturating_mul(16)];
        let error = prepare_pftl_uniswap_bridge_receipt(receipts, fixture.receipt(2))
            .expect_err("row limit rejects before publication");
        assert!(error.to_string().contains("history limit"), "{error}");
    }
}
