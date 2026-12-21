fn run_cli_group_05(command: &str, flags: &[String]) -> Result<(), String> {
    match command {
        "pftl-swap-quote" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let nav_amount_atoms = parse_u64_flag(flags, "--amount-atoms")?;
            let direction = match flag_value(flags, "--direction") {
                Some("issue") => PftlSwapDirection::Issue,
                Some("redeem") => PftlSwapDirection::Redeem,
                Some(_) => return Err("--direction must be issue or redeem".to_string()),
                None => return Err("missing --direction".to_string()),
            };
            let output_mode = match flag_value(flags, "--output-mode").unwrap_or("private") {
                "private" => PftlSwapOutputMode::Private,
                "transparent" => PftlSwapOutputMode::Transparent,
                _ => return Err("--output-mode must be private or transparent".to_string()),
            };
            let quote = build_pftl_swap_quote(PftlSwapQuoteOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                request: PftlSwapQuoteRequestV1 {
                    direction,
                    nav_amount_atoms,
                    output_mode,
                },
                quote_ttl_blocks: parse_optional_u64_flag(flags, "--ttl-blocks")?.unwrap_or(2),
                maximum_fee_atoms: parse_optional_u64_flag(flags, "--maximum-fee-atoms")?
                    .unwrap_or(1),
            })
            .map_err(|error| format!("pftl-swap-quote failed: {error}"))?;
            let json = serde_json::to_string_pretty(&quote)
                .map_err(|error| format!("PFTL swap quote serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "market-ops-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let epoch = flag_value(flags, "--epoch")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--epoch must be a u64".to_string())
                })
                .transpose()?;
            let report = market_ops_status(MarketOpsStatusOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
                epoch,
            })
            .map_err(|error| format!("market-ops-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("market ops status serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "market-ops-operation-bundle" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let policy_file = flag_value(flags, "--policy-file").ok_or("missing --policy-file")?;
            let policy_inputs_file =
                flag_value(flags, "--policy-inputs-file").ok_or("missing --policy-inputs-file")?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let evm_chain_id = parse_u64_flag(flags, "--evm-chain-id")?;
            let adapter_address =
                flag_value(flags, "--adapter-address").ok_or("missing --adapter-address")?;
            let vault_address =
                flag_value(flags, "--vault-address").ok_or("missing --vault-address")?;
            let mint_controller_address = flag_value(flags, "--mint-controller-address")
                .ok_or("missing --mint-controller-address")?;
            let data_window_start = parse_u64_flag(flags, "--data-window-start")?;
            let data_window_end = parse_u64_flag(flags, "--data-window-end")?;
            let valid_after = parse_u64_flag(flags, "--valid-after")?;
            let expires_at = parse_u64_flag(flags, "--expires-at")?;
            let funded_alignment_reserve_usd_e8 =
                parse_u128_flag(flags, "--funded-alignment-reserve-usd-e8")?;
            let bundle = market_ops_operation_bundle(MarketOpsOperationBundleOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
                issuer: flag_value(flags, "--issuer").map(str::to_string),
                epoch: parse_optional_u64_flag(flags, "--epoch")?,
                policy_file: PathBuf::from(policy_file),
                policy_inputs_file: PathBuf::from(policy_inputs_file),
                bundle_dir: PathBuf::from(bundle_dir),
                overwrite: flag_present(flags, "--overwrite"),
                encoding_version: parse_optional_u32_flag(flags, "--encoding-version")?
                    .unwrap_or(1),
                evm_chain_id,
                adapter_address: adapter_address.to_string(),
                vault_address: vault_address.to_string(),
                mint_controller_address: mint_controller_address.to_string(),
                funded_alignment_reserve_usd_e8,
                discount_trigger_bps: parse_optional_u32_flag(flags, "--discount-trigger-bps")?
                    .unwrap_or(100),
                premium_trigger_bps: parse_optional_u32_flag(flags, "--premium-trigger-bps")?
                    .unwrap_or(100),
                data_window_start,
                data_window_end,
                valid_after,
                expires_at,
                cooldown_seconds: parse_optional_u64_flag(flags, "--cooldown-seconds")?
                    .unwrap_or(0),
                nonce: flag_value(flags, "--nonce").map(str::to_string),
                previous_market_state_hash: flag_value(flags, "--previous-market-state-hash")
                    .map(str::to_string),
            })
            .map_err(|error| format!("market-ops-operation-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&bundle).map_err(|error| {
                format!("market ops operation bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let report = vault_bridge_status(VaultBridgeStatusOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
            })
            .map_err(|error| format!("vault-bridge-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset status serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "pfusdc-ingress-preflight" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = pfusdc_ingress_preflight(PfusdcIngressPreflightOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: flag_value(flags, "--asset-id")
                    .ok_or("missing --asset-id")?
                    .to_string(),
                pftl_recipient: flag_value(flags, "--recipient")
                    .ok_or("missing --recipient")?
                    .to_string(),
                ethereum_depositor: flag_value(flags, "--depositor")
                    .ok_or("missing --depositor")?
                    .to_string(),
                amount_atoms: parse_u64_flag(flags, "--amount-atoms")?,
            })
            .map_err(|error| format!("pfusdc-ingress-preflight failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("pfUSDC ingress preflight serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-conservation-audit" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let source_rpc_url =
                flag_value(flags, "--source-rpc-url").ok_or("missing --source-rpc-url")?;
            let cast_binary = flag_value(flags, "--cast-bin").unwrap_or("cast");
            let vault_interface_lineage_manifest =
                flag_value(flags, "--vault-interface-lineage-manifest")
                    .ok_or("missing --vault-interface-lineage-manifest")?;
            let report = vault_bridge_conservation_audit(VaultBridgeConservationOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
                source_rpc_url: source_rpc_url.to_string(),
                cast_binary: PathBuf::from(cast_binary),
                vault_interface_lineage_manifest: PathBuf::from(vault_interface_lineage_manifest),
            })
            .map_err(|error| format!("vault-bridge-conservation-audit failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge conservation serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-routes" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = navcoin_bridge_routes(NavcoinBridgeRoutesOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("navcoin-bridge-routes failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("navcoin bridge routes serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-packet" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let packet_hash = flag_value(flags, "--packet-hash").ok_or("missing --packet-hash")?;
            let report = navcoin_bridge_packet(NavcoinBridgePacketOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                packet_hash: packet_hash.to_string(),
            })
            .map_err(|error| format!("navcoin-bridge-packet failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("navcoin bridge packet serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-claims" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let limit = parse_optional_u64_flag(flags, "--limit")?
                .map(|value| {
                    usize::try_from(value).map_err(|_| "--limit does not fit in usize".to_string())
                })
                .transpose()?;
            let report = navcoin_bridge_claims(NavcoinBridgeClaimsOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                limit,
                include_terminal: flag_present(flags, "--include-terminal"),
            })
            .map_err(|error| format!("navcoin-bridge-claims failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("navcoin bridge claims serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-supply-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let report = navcoin_bridge_supply_status(NavcoinBridgeSupplyStatusOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
            })
            .map_err(|error| format!("navcoin-bridge-supply-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge supply status serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-receipt-replay" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let report = navcoin_bridge_receipt_replay(NavcoinBridgeReceiptReplayOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
            })
            .map_err(|error| format!("navcoin-bridge-receipt-replay failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge receipt replay serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-route-init" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let config_file = flag_value(flags, "--config-file").ok_or("missing --config-file")?;
            let report = navcoin_bridge_route_init(NavcoinBridgeRouteInitOptions {
                data_dir: PathBuf::from(data_dir),
                config_file: PathBuf::from(config_file),
                ethereum_chain_id: parse_u64_flag(flags, "--ethereum-chain-id")?,
                latest_finalized_nav_epoch: parse_u64_flag(flags, "--latest-finalized-nav-epoch")?,
                return_finality_blocks: parse_u64_flag(flags, "--return-finality-blocks")?,
                replace: flag_present(flags, "--replace"),
            })
            .map_err(|error| format!("navcoin-bridge-route-init failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge route init serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-launch-config-template" => {
            let route_config_file =
                flag_value(flags, "--route-config-file").ok_or("missing --route-config-file")?;
            let official_uniswap_file = flag_value(flags, "--official-uniswap-file")
                .ok_or("missing --official-uniswap-file")?;
            let usdc_token = flag_value(flags, "--usdc-token").ok_or("missing --usdc-token")?;
            let receipt_verifier =
                flag_value(flags, "--receipt-verifier").ok_or("missing --receipt-verifier")?;
            let uniswap_pool_key_hash = flag_value(flags, "--uniswap-pool-key-hash")
                .ok_or("missing --uniswap-pool-key-hash")?;
            let pricing_reserve_packet_hash = flag_value(flags, "--pricing-reserve-packet-hash")
                .ok_or("missing --pricing-reserve-packet-hash")?;
            let position_recipient =
                flag_value(flags, "--position-recipient").ok_or("missing --position-recipient")?;
            let output_file = flag_value(flags, "--output-file").ok_or("missing --output-file")?;
            let report =
                navcoin_bridge_launch_config_template(NavcoinBridgeLaunchConfigTemplateOptions {
                    route_config_file: PathBuf::from(route_config_file),
                    official_uniswap_file: PathBuf::from(official_uniswap_file),
                    usdc_token: usdc_token.to_string(),
                    receipt_verifier: receipt_verifier.to_string(),
                    uniswap_pool_key_hash: uniswap_pool_key_hash.to_string(),
                    pricing_reserve_packet_hash: pricing_reserve_packet_hash.to_string(),
                    nav_price_settlement_atoms_per_nav_atom: parse_u64_flag(
                        flags,
                        "--nav-price-settlement-atoms-per-nav-atom",
                    )?,
                    tick_lower: parse_i32_flag(flags, "--tick-lower")?,
                    tick_upper: parse_i32_flag(flags, "--tick-upper")?,
                    fee_pips: parse_u32_flag(flags, "--fee-pips")?,
                    position_recipient: position_recipient.to_string(),
                    output_file: PathBuf::from(output_file),
                    overwrite: flag_present(flags, "--overwrite"),
                })
                .map_err(|error| {
                    format!("navcoin-bridge-launch-config-template failed: {error}")
                })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge launch config template serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-launch-config-init" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let launch_config_file =
                flag_value(flags, "--launch-config-file").ok_or("missing --launch-config-file")?;
            let report = navcoin_bridge_launch_config_init(NavcoinBridgeLaunchConfigInitOptions {
                data_dir: PathBuf::from(data_dir),
                launch_config_file: PathBuf::from(launch_config_file),
                replace: flag_present(flags, "--replace"),
            })
            .map_err(|error| format!("navcoin-bridge-launch-config-init failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge launch config init serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-record-fork-rehearsal" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let evidence_file =
                flag_value(flags, "--evidence-file").ok_or("missing --evidence-file")?;
            let report =
                navcoin_bridge_record_fork_rehearsal(NavcoinBridgeRecordForkRehearsalOptions {
                    data_dir: PathBuf::from(data_dir),
                    route_id: route_id.to_string(),
                    evidence_file: PathBuf::from(evidence_file),
                })
                .map_err(|error| format!("navcoin-bridge-record-fork-rehearsal failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge fork rehearsal serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-packet-preflight" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let packet_file = flag_value(flags, "--packet-file").ok_or("missing --packet-file")?;
            let report = navcoin_bridge_packet_preflight(NavcoinBridgePacketPreflightOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                packet_file: PathBuf::from(packet_file),
            })
            .map_err(|error| format!("navcoin-bridge-packet-preflight failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge packet preflight serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-primary-subscribe" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let request_file =
                flag_value(flags, "--request-file").ok_or("missing --request-file")?;
            let report = navcoin_bridge_primary_subscribe(NavcoinBridgePrimarySubscribeOptions {
                data_dir: PathBuf::from(data_dir),
                request_file: PathBuf::from(request_file),
            })
            .map_err(|error| format!("navcoin-bridge-primary-subscribe failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge primary subscribe serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-export-debit" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let request_file =
                flag_value(flags, "--request-file").ok_or("missing --request-file")?;
            let report = navcoin_bridge_export_debit(NavcoinBridgeExportDebitOptions {
                data_dir: PathBuf::from(data_dir),
                request_file: PathBuf::from(request_file),
            })
            .map_err(|error| format!("navcoin-bridge-export-debit failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge export debit serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-destination-consume" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let packet_hash = flag_value(flags, "--packet-hash").ok_or("missing --packet-hash")?;
            let report =
                navcoin_bridge_destination_consume(NavcoinBridgeDestinationConsumeOptions {
                    data_dir: PathBuf::from(data_dir),
                    route_id: route_id.to_string(),
                    packet_hash: packet_hash.to_string(),
                })
                .map_err(|error| format!("navcoin-bridge-destination-consume failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge destination consume serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-refund-source" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let request_file =
                flag_value(flags, "--request-file").ok_or("missing --request-file")?;
            let report = navcoin_bridge_refund_source(NavcoinBridgeRefundSourceOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                request_file: PathBuf::from(request_file),
            })
            .map_err(|error| format!("navcoin-bridge-refund-source failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge refund source serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-record-return-burn" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let request_file =
                flag_value(flags, "--request-file").ok_or("missing --request-file")?;
            let report = navcoin_bridge_record_return_burn(NavcoinBridgeRecordReturnBurnOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                request_file: PathBuf::from(request_file),
            })
            .map_err(|error| format!("navcoin-bridge-record-return-burn failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge record return burn serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-return-burn-request" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let ethereum_sender =
                flag_value(flags, "--ethereum-sender").ok_or("missing --ethereum-sender")?;
            let pftl_recipient =
                flag_value(flags, "--pftl-recipient").ok_or("missing --pftl-recipient")?;
            let return_nonce =
                flag_value(flags, "--return-nonce").ok_or("missing --return-nonce")?;
            let output_file = flag_value(flags, "--output-file").ok_or("missing --output-file")?;
            let report =
                navcoin_bridge_return_burn_request(NavcoinBridgeReturnBurnRequestOptions {
                    data_dir: PathBuf::from(data_dir),
                    route_id: route_id.to_string(),
                    ethereum_sender: ethereum_sender.to_string(),
                    pftl_recipient: pftl_recipient.to_string(),
                    amount_atoms: parse_u64_flag(flags, "--amount-atoms")?,
                    return_nonce: return_nonce.to_string(),
                    burn_height: parse_u64_flag(flags, "--burn-height")?,
                    output_file: PathBuf::from(output_file),
                    overwrite: flag_present(flags, "--overwrite"),
                })
                .map_err(|error| format!("navcoin-bridge-return-burn-request failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge return burn request serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "navcoin-bridge-import-return" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let route_id = flag_value(flags, "--route-id").ok_or("missing --route-id")?;
            let burn_event_hash =
                flag_value(flags, "--burn-event-hash").ok_or("missing --burn-event-hash")?;
            let pftl_recipient =
                flag_value(flags, "--pftl-recipient").ok_or("missing --pftl-recipient")?;
            let report = navcoin_bridge_import_return(NavcoinBridgeImportReturnOptions {
                data_dir: PathBuf::from(data_dir),
                route_id: route_id.to_string(),
                burn_event_hash: burn_event_hash.to_string(),
                pftl_recipient: pftl_recipient.to_string(),
            })
            .map_err(|error| format!("navcoin-bridge-import-return failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("navcoin bridge import return serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-receipts" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let report = vault_bridge_receipts(VaultBridgeReceiptsOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
                bucket_id: flag_value(flags, "--bucket-id").map(str::to_string),
            })
            .map_err(|error| format!("vault-bridge-receipts failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset receipts serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-asset-id" => {
            let pftl_chain_id =
                flag_value(flags, "--pftl-chain-id").ok_or("missing --pftl-chain-id")?;
            let issuer = flag_value(flags, "--issuer").ok_or("missing --issuer")?;
            let asset_code = flag_value(flags, "--asset-code").ok_or("missing --asset-code")?;
            let asset_version = flag_value(flags, "--asset-version")
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "--asset-version must be a u32".to_string())?;
            let report = vault_bridge_asset_id(VaultBridgeAssetIdOptions {
                pftl_chain_id: pftl_chain_id.to_string(),
                issuer: issuer.to_string(),
                asset_code: asset_code.to_string(),
                asset_version,
                env_file: flag_value(flags, "--env-file").map(PathBuf::from),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("vault-bridge-asset-id failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("vault bridge asset id serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-bootstrap-bundle" => {
            let pftl_chain_id =
                flag_value(flags, "--pftl-chain-id").ok_or("missing --pftl-chain-id")?;
            let source_chain_id = flag_value(flags, "--source-chain-id")
                .ok_or("missing --source-chain-id")?
                .parse::<u64>()
                .map_err(|_| "--source-chain-id must be a u64".to_string())?;
            let vault_address =
                flag_value(flags, "--vault-address").ok_or("missing --vault-address")?;
            let token_address =
                flag_value(flags, "--token-address").ok_or("missing --token-address")?;
            let issuer = flag_value(flags, "--issuer").ok_or("missing --issuer")?;
            let asset_code = flag_value(flags, "--asset-code").ok_or("missing --asset-code")?;
            let valuation_policy_hash = flag_value(flags, "--valuation-policy-hash")
                .ok_or("missing --valuation-policy-hash")?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let asset_version = flag_value(flags, "--asset-version")
                .unwrap_or("1")
                .parse::<u32>()
                .map_err(|_| "--asset-version must be a u32".to_string())?;
            let asset_precision = flag_value(flags, "--asset-precision")
                .ok_or("missing --asset-precision")?
                .parse::<u8>()
                .map_err(|_| "--asset-precision must be a u8".to_string())?;
            let valuation_unit =
                flag_value(flags, "--valuation-unit").ok_or("missing --valuation-unit")?;
            let max_supply = flag_value(flags, "--max-supply")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--max-supply must be a u64".to_string())
                })
                .transpose()?;
            let max_snapshot_age_blocks = flag_value(flags, "--max-snapshot-age-blocks")
                .unwrap_or("100")
                .parse::<u64>()
                .map_err(|_| "--max-snapshot-age-blocks must be a u64".to_string())?;
            let challenge_window_blocks = flag_value(flags, "--challenge-window-blocks")
                .unwrap_or("1")
                .parse::<u64>()
                .map_err(|_| "--challenge-window-blocks must be a u64".to_string())?;
            let max_epoch_gap_blocks = flag_value(flags, "--max-epoch-gap-blocks")
                .unwrap_or("100")
                .parse::<u64>()
                .map_err(|_| "--max-epoch-gap-blocks must be a u64".to_string())?;
            let settle_deadline_blocks = flag_value(flags, "--settle-deadline-blocks")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--settle-deadline-blocks must be a u64".to_string())?;
            let min_challenge_bond = flag_value(flags, "--min-challenge-bond")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--min-challenge-bond must be a u64".to_string())?;
            let min_attestations = flag_value(flags, "--min-attestations")
                .unwrap_or("1")
                .parse::<u64>()
                .map_err(|_| "--min-attestations must be a u64".to_string())?;
            let tolerance_bp = flag_value(flags, "--tolerance-bp")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--tolerance-bp must be a u64".to_string())?;
            let bridge_observer_min_confirmations =
                flag_value(flags, "--bridge-observer-min-confirmations")
                    .unwrap_or("0")
                    .parse::<u64>()
                    .map_err(|_| "--bridge-observer-min-confirmations must be a u64".to_string())?;
            let max_proof_bytes = flag_value(flags, "--max-proof-bytes")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--max-proof-bytes must be a u64".to_string())?;
            let max_public_values_bytes = flag_value(flags, "--max-public-values-bytes")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--max-public-values-bytes must be a u64".to_string())?;
            let trust_limit = flag_value(flags, "--trust-limit")
                .unwrap_or("1000000000000000")
                .parse::<u64>()
                .map_err(|_| "--trust-limit must be a u64".to_string())?;
            let trust_reserve_paid = flag_value(flags, "--trust-reserve-paid")
                .unwrap_or("10")
                .parse::<u64>()
                .map_err(|_| "--trust-reserve-paid must be a u64".to_string())?;
            let trust_accounts = flag_value(flags, "--trust-accounts")
                .map(|value| {
                    value
                        .split(',')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_string)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let report = vault_bridge_bootstrap_bundle(VaultBridgeBootstrapBundleOptions {
                pftl_chain_id: pftl_chain_id.to_string(),
                source_chain_id,
                vault_address: vault_address.to_string(),
                token_address: token_address.to_string(),
                issuer: issuer.to_string(),
                reserve_operator: flag_value(flags, "--reserve-operator")
                    .unwrap_or(issuer)
                    .to_string(),
                redemption_account: flag_value(flags, "--redemption-account")
                    .unwrap_or(issuer)
                    .to_string(),
                asset_code: asset_code.to_string(),
                asset_version,
                asset_precision,
                asset_display_name: flag_value(flags, "--asset-display-name")
                    .unwrap_or(asset_code)
                    .to_string(),
                max_supply,
                valuation_unit: valuation_unit.to_string(),
                verifier_kind: flag_value(flags, "--verifier-kind")
                    .unwrap_or(NAV_PROFILE_VERIFIER_MULTI_FETCH)
                    .to_string(),
                max_snapshot_age_blocks,
                challenge_window_blocks,
                max_epoch_gap_blocks,
                settle_deadline_blocks,
                min_challenge_bond,
                min_attestations,
                tolerance_bp,
                bridge_observer_min_confirmations,
                valuation_policy_hash: valuation_policy_hash.to_string(),
                vault_bridge_route_policy_hash: flag_value(
                    flags,
                    "--vault-bridge-route-policy-hash",
                )
                .unwrap_or("")
                .to_string(),
                sp1_program_vkey: flag_value(flags, "--sp1-program-vkey")
                    .unwrap_or("")
                    .to_string(),
                sp1_proof_encoding: flag_value(flags, "--sp1-proof-encoding")
                    .unwrap_or("")
                    .to_string(),
                max_proof_bytes,
                max_public_values_bytes,
                trust_accounts,
                trust_limit,
                trust_reserve_paid,
                bundle_dir: PathBuf::from(bundle_dir),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("vault-bridge-bootstrap-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge bootstrap bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-deposit-intent" => {
            let source_chain_id = flag_value(flags, "--source-chain-id")
                .ok_or("missing --source-chain-id")?
                .parse::<u64>()
                .map_err(|_| "--source-chain-id must be a u64".to_string())?;
            let vault_address =
                flag_value(flags, "--vault-address").ok_or("missing --vault-address")?;
            let token_address =
                flag_value(flags, "--token-address").ok_or("missing --token-address")?;
            let depositor = flag_value(flags, "--depositor").ok_or("missing --depositor")?;
            let amount_atoms = flag_value(flags, "--amount-atoms")
                .ok_or("missing --amount-atoms")?
                .parse::<u64>()
                .map_err(|_| "--amount-atoms must be a u64".to_string())?;
            let pftl_recipient =
                flag_value(flags, "--pftl-recipient").ok_or("missing --pftl-recipient")?;
            let nonce = flag_value(flags, "--nonce").ok_or("missing --nonce")?;
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let policy_hash = flag_value(flags, "--policy-hash").ok_or("missing --policy-hash")?;
            let route_epoch = flag_value(flags, "--route-epoch")
                .ok_or("missing --route-epoch")?
                .parse::<u32>()
                .map_err(|_| "--route-epoch must be a u32".to_string())?;
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--expires-at-height must be a u64".to_string())
                })
                .transpose()?;
            let report = vault_bridge_deposit_intent(VaultBridgeDepositIntentOptions {
                source_chain_id,
                vault_address: vault_address.to_string(),
                token_address: token_address.to_string(),
                depositor: depositor.to_string(),
                amount_atoms,
                pftl_recipient: pftl_recipient.to_string(),
                nonce: nonce.to_string(),
                asset_id: asset_id.to_string(),
                policy_hash: policy_hash.to_string(),
                route_epoch,
                proposer: flag_value(flags, "--proposer").map(str::to_string),
                expires_at_height,
                bundle_dir: flag_value(flags, "--bundle").map(PathBuf::from),
            })
            .map_err(|error| format!("vault-bridge-deposit-intent failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset deposit intent serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-deposit-plan" => {
            let log_file = flag_value(flags, "--log-file").map(PathBuf::from);
            let receipt_file = flag_value(flags, "--receipt-file").map(PathBuf::from);
            if log_file.is_none() && receipt_file.is_none() {
                return Err("missing --log-file or --receipt-file".to_string());
            }
            if log_file.is_some() && receipt_file.is_some() {
                return Err("use only one of --log-file or --receipt-file".to_string());
            }
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let policy_hash = flag_value(flags, "--policy-hash").ok_or("missing --policy-hash")?;
            let proposer = flag_value(flags, "--proposer").ok_or("missing --proposer")?;
            let finalizer = flag_value(flags, "--finalizer").unwrap_or(proposer);
            let claimer = flag_value(flags, "--claimer").unwrap_or(proposer);
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let observer_confirmation_depth = flag_value(flags, "--observer-confirmation-depth")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--observer-confirmation-depth must be a u64".to_string())
                })
                .transpose()?;
            let report = vault_bridge_deposit_plan(VaultBridgeDepositPlanOptions {
                log_file,
                receipt_file,
                vault_address: flag_value(flags, "--vault-address").map(str::to_string),
                token_address: flag_value(flags, "--token-address").map(str::to_string),
                asset_id: asset_id.to_string(),
                policy_hash: policy_hash.to_string(),
                route_epoch: flag_value(flags, "--route-epoch")
                    .unwrap_or("0")
                    .parse::<u32>()
                    .map_err(|_| "--route-epoch must be a u32".to_string())?,
                proposer: proposer.to_string(),
                finalizer: finalizer.to_string(),
                claimer: claimer.to_string(),
                attestor: flag_value(flags, "--attestor").map(str::to_string),
                observer_confirmation_depth,
                expires_at_height,
                source_proof_kind: flag_value(flags, "--source-proof-kind").map(str::to_string),
                source_proof_hash: flag_value(flags, "--source-proof-hash").map(str::to_string),
                source_public_values_hash: flag_value(flags, "--source-public-values-hash")
                    .map(str::to_string),
                source_proof_file: flag_value(flags, "--source-proof-file").map(PathBuf::from),
                source_public_values_file: flag_value(flags, "--source-public-values-file")
                    .map(PathBuf::from),
            })
            .map_err(|error| format!("vault-bridge-deposit-plan failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset bridge deposit plan serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-deposit-relay-bundle" => {
            let log_file = flag_value(flags, "--log-file").map(PathBuf::from);
            let receipt_file = flag_value(flags, "--receipt-file").map(PathBuf::from);
            if log_file.is_none() && receipt_file.is_none() {
                return Err("missing --log-file or --receipt-file".to_string());
            }
            if log_file.is_some() && receipt_file.is_some() {
                return Err("use only one of --log-file or --receipt-file".to_string());
            }
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let policy_hash = flag_value(flags, "--policy-hash").ok_or("missing --policy-hash")?;
            let proposer = flag_value(flags, "--proposer").ok_or("missing --proposer")?;
            let finalizer = flag_value(flags, "--finalizer").unwrap_or(proposer);
            let claimer = flag_value(flags, "--claimer").unwrap_or(proposer);
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let observer_confirmation_depth = flag_value(flags, "--observer-confirmation-depth")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--observer-confirmation-depth must be a u64".to_string())
                })
                .transpose()?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let report = vault_bridge_deposit_relay_bundle(VaultBridgeDepositRelayBundleOptions {
                plan_options: VaultBridgeDepositPlanOptions {
                    log_file,
                    receipt_file,
                    vault_address: flag_value(flags, "--vault-address").map(str::to_string),
                    token_address: flag_value(flags, "--token-address").map(str::to_string),
                    asset_id: asset_id.to_string(),
                    policy_hash: policy_hash.to_string(),
                    route_epoch: flag_value(flags, "--route-epoch")
                        .unwrap_or("0")
                        .parse::<u32>()
                        .map_err(|_| "--route-epoch must be a u32".to_string())?,
                    proposer: proposer.to_string(),
                    finalizer: finalizer.to_string(),
                    claimer: claimer.to_string(),
                    attestor: flag_value(flags, "--attestor").map(str::to_string),
                    observer_confirmation_depth,
                    expires_at_height,
                    source_proof_kind: flag_value(flags, "--source-proof-kind").map(str::to_string),
                    source_proof_hash: flag_value(flags, "--source-proof-hash").map(str::to_string),
                    source_public_values_hash: flag_value(flags, "--source-public-values-hash")
                        .map(str::to_string),
                    source_proof_file: flag_value(flags, "--source-proof-file").map(PathBuf::from),
                    source_public_values_file: flag_value(flags, "--source-public-values-file")
                        .map(PathBuf::from),
                },
                bundle_dir: PathBuf::from(bundle_dir),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("vault-bridge-deposit-relay-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset deposit relay bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-deposit-relay-rpc-bundle" => {
            let source_rpc_url =
                flag_value(flags, "--source-rpc-url").ok_or("missing --source-rpc-url")?;
            let tx_hash = flag_value(flags, "--tx-hash").ok_or("missing --tx-hash")?;
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let policy_hash = flag_value(flags, "--policy-hash").ok_or("missing --policy-hash")?;
            let proposer = flag_value(flags, "--proposer").ok_or("missing --proposer")?;
            let finalizer = flag_value(flags, "--finalizer").unwrap_or(proposer);
            let claimer = flag_value(flags, "--claimer").unwrap_or(proposer);
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let report =
                vault_bridge_deposit_relay_rpc_bundle(VaultBridgeDepositRelayRpcBundleOptions {
                    source_rpc_url: source_rpc_url.to_string(),
                    tx_hash: tx_hash.to_string(),
                    cast_binary: flag_value(flags, "--cast-bin")
                        .unwrap_or("cast")
                        .to_string(),
                    plan_options: VaultBridgeDepositPlanOptions {
                        log_file: None,
                        receipt_file: None,
                        vault_address: flag_value(flags, "--vault-address").map(str::to_string),
                        token_address: flag_value(flags, "--token-address").map(str::to_string),
                        asset_id: asset_id.to_string(),
                        policy_hash: policy_hash.to_string(),
                        route_epoch: flag_value(flags, "--route-epoch")
                            .unwrap_or("0")
                            .parse::<u32>()
                            .map_err(|_| "--route-epoch must be a u32".to_string())?,
                        proposer: proposer.to_string(),
                        finalizer: finalizer.to_string(),
                        claimer: claimer.to_string(),
                        attestor: flag_value(flags, "--attestor").map(str::to_string),
                        observer_confirmation_depth: None,
                        expires_at_height,
                        source_proof_kind: flag_value(flags, "--source-proof-kind")
                            .map(str::to_string),
                        source_proof_hash: flag_value(flags, "--source-proof-hash")
                            .map(str::to_string),
                        source_public_values_hash: flag_value(flags, "--source-public-values-hash")
                            .map(str::to_string),
                        source_proof_file: flag_value(flags, "--source-proof-file")
                            .map(PathBuf::from),
                        source_public_values_file: flag_value(flags, "--source-public-values-file")
                            .map(PathBuf::from),
                    },
                    bundle_dir: PathBuf::from(bundle_dir),
                    overwrite: flag_present(flags, "--overwrite"),
                })
                .map_err(|error| {
                    format!("vault-bridge-deposit-relay-rpc-bundle failed: {error}")
                })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset RPC deposit relay bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-burn-to-redeem-bundle" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let owner = flag_value(flags, "--owner").ok_or("missing --owner")?;
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let amount_atoms = flag_value(flags, "--amount-atoms")
                .ok_or("missing --amount-atoms")?
                .parse::<u64>()
                .map_err(|_| "--amount-atoms must be a u64".to_string())?;
            let destination_ref =
                flag_value(flags, "--destination-ref").ok_or("missing --destination-ref")?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let epoch = flag_value(flags, "--epoch")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--epoch must be a u64".to_string())
                })
                .transpose()?;
            let report = postfiat_node::vault_bridge_burn_to_redeem_bundle_with_venue(
                VaultBridgeBurnToRedeemBundleOptions {
                    data_dir: PathBuf::from(data_dir),
                    owner: owner.to_string(),
                    issuer: flag_value(flags, "--issuer").map(str::to_string),
                    asset_id: asset_id.to_string(),
                    bucket_id: flag_value(flags, "--bucket-id").map(str::to_string),
                    amount_atoms,
                    epoch,
                    reserve_packet_hash: flag_value(flags, "--reserve-packet-hash")
                        .map(str::to_string),
                    destination_ref: destination_ref.to_string(),
                    bundle_dir: PathBuf::from(bundle_dir),
                    overwrite: flag_present(flags, "--overwrite"),
                },
                flag_value(flags, "--venue-file").map(PathBuf::from),
            )
            .map_err(|error| format!("vault-bridge-burn-to-redeem-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge burn-to-redeem bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-withdrawal-plan" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let redemption_id =
                flag_value(flags, "--redemption-id").ok_or("missing --redemption-id")?;
            let pftl_finalized_height = flag_value(flags, "--pftl-finalized-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--pftl-finalized-height must be a u64".to_string())
                })
                .transpose()?;
            let evm_chain_id = flag_value(flags, "--evm-chain-id")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--evm-chain-id must be a u64".to_string())
                })
                .transpose()?;
            let report = vault_bridge_withdrawal_plan(VaultBridgeWithdrawalPlanOptions {
                data_dir: PathBuf::from(data_dir),
                asset_id: asset_id.to_string(),
                redemption_id: redemption_id.to_string(),
                pftl_finalized_height,
                evm_chain_id,
                verifier_address: flag_value(flags, "--verifier-address").map(str::to_string),
                signatures_file: flag_value(flags, "--signatures-file").map(PathBuf::from),
            })
            .map_err(|error| format!("vault-bridge-withdrawal-plan failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset withdrawal plan serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-withdrawal-signature-bundle" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let redemption_id =
                flag_value(flags, "--redemption-id").ok_or("missing --redemption-id")?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let pftl_finalized_height = flag_value(flags, "--pftl-finalized-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--pftl-finalized-height must be a u64".to_string())
                })
                .transpose()?;
            let evm_chain_id = flag_value(flags, "--evm-chain-id")
                .ok_or("missing --evm-chain-id")?
                .parse::<u64>()
                .map_err(|_| "--evm-chain-id must be a u64".to_string())?;
            let verifier_address =
                flag_value(flags, "--verifier-address").ok_or("missing --verifier-address")?;
            let report = vault_bridge_withdrawal_signature_bundle(
                VaultBridgeWithdrawalSignatureBundleOptions {
                    plan_options: VaultBridgeWithdrawalPlanOptions {
                        data_dir: PathBuf::from(data_dir),
                        asset_id: asset_id.to_string(),
                        redemption_id: redemption_id.to_string(),
                        pftl_finalized_height,
                        evm_chain_id: Some(evm_chain_id),
                        verifier_address: Some(verifier_address.to_string()),
                        signatures_file: None,
                    },
                    bundle_dir: PathBuf::from(bundle_dir),
                    relay_bundle_dir: flag_value(flags, "--relay-bundle").map(PathBuf::from),
                    overwrite: flag_present(flags, "--overwrite"),
                },
            )
            .map_err(|error| format!("vault-bridge-withdrawal-signature-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!(
                    "vault bridge asset withdrawal signature bundle serialization failed: {error}"
                )
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-withdrawal-relay-bundle" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let redemption_id =
                flag_value(flags, "--redemption-id").ok_or("missing --redemption-id")?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let pftl_finalized_height = flag_value(flags, "--pftl-finalized-height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--pftl-finalized-height must be a u64".to_string())
                })
                .transpose()?;
            let evm_chain_id = flag_value(flags, "--evm-chain-id")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--evm-chain-id must be a u64".to_string())
                })
                .transpose()?;
            let report =
                vault_bridge_withdrawal_relay_bundle(VaultBridgeWithdrawalRelayBundleOptions {
                    plan_options: VaultBridgeWithdrawalPlanOptions {
                        data_dir: PathBuf::from(data_dir),
                        asset_id: asset_id.to_string(),
                        redemption_id: redemption_id.to_string(),
                        pftl_finalized_height,
                        evm_chain_id,
                        verifier_address: flag_value(flags, "--verifier-address")
                            .map(str::to_string),
                        signatures_file: flag_value(flags, "--signatures-file").map(PathBuf::from),
                    },
                    bundle_dir: PathBuf::from(bundle_dir),
                    overwrite: flag_present(flags, "--overwrite"),
                })
                .map_err(|error| format!("vault-bridge-withdrawal-relay-bundle failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset withdrawal relay bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-export-reserve-packet" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let asset_id = flag_value(flags, "--asset-id").ok_or("missing --asset-id")?;
            let epoch = flag_value(flags, "--epoch")
                .ok_or("missing --epoch")?
                .parse::<u64>()
                .map_err(|_| "--epoch must be a u64".to_string())?;
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let bundle = export_vault_bridge_reserve_replay_bundle(
                VaultBridgeReserveReplayBundleExportOptions {
                    data_dir: PathBuf::from(data_dir),
                    asset_id: asset_id.to_string(),
                    epoch,
                    bundle_dir: PathBuf::from(bundle_dir),
                    overwrite: flag_present(flags, "--overwrite"),
                },
            )
            .map_err(|error| format!("vault-bridge-export-reserve-packet failed: {error}"))?;
            let json = serde_json::to_string_pretty(&bundle).map_err(|error| {
                format!("vault bridge asset reserve replay bundle serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "vault-bridge-replay-reserve-packet" => {
            let bundle_dir = flag_value(flags, "--bundle").ok_or("missing --bundle")?;
            let report =
                replay_vault_bridge_reserve_bundle(VaultBridgeReserveReplayBundleVerifyOptions {
                    bundle_dir: PathBuf::from(bundle_dir),
                })
                .map_err(|error| format!("vault-bridge-replay-reserve-packet failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("vault bridge asset reserve replay report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "verify-payment-finality" => {
            let dir = flag_value(flags, "--data-dir").ok_or("missing --data-dir")?;
            let chain = flag_value(flags, "--chain-id").ok_or("missing --chain-id")?;
            let genesis = flag_value(flags, "--genesis-hash").ok_or("missing --genesis-hash")?;
            let root = flag_value(flags, "--genesis-registry-root")
                .ok_or("missing --genesis-registry-root")?;
            let tx_id = match (
                flag_value(flags, "--tx-id"),
                flag_value(flags, "--signed-payment"),
            ) {
                (Some(id), None) => id.to_owned(),
                (None, Some(file)) => {
                    let raw = std::fs::read(file).map_err(|e| e.to_string())?;
                    let envelope: serde_json::Value =
                        serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
                    match envelope
                        .pointer("/unsigned/transaction_kind")
                        .and_then(|v| v.as_str())
                    {
                        Some(postfiat_types::TRANSFER_TRANSACTION_KIND) => {
                            let signed =
                                serde_json::from_value(envelope).map_err(|e| e.to_string())?;
                            postfiat_execution::transfer_tx_id(&signed)
                        }
                        Some(postfiat_types::PAYMENT_V2_TRANSACTION_KIND) => {
                            let signed =
                                serde_json::from_value(envelope).map_err(|e| e.to_string())?;
                            postfiat_execution::payment_v2_tx_id(&signed)
                        }
                        _ => return Err("unsupported signed payment kind".into()),
                    }
                }
                _ => return Err("pass exactly one of --tx-id or --signed-payment".into()),
            };
            let pins: Vec<postfiat_node::PaymentCommitteePin> =
                match flag_value(flags, "--historical-committee-pins") {
                    Some(path) => serde_json::from_reader(
                        std::fs::File::open(path).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| format!("invalid historical committee pin file: {e}"))?,
                    None => Vec::new(),
                };
            let evidence = postfiat_node::verify_payment_finality_with_pins(
                std::path::Path::new(dir),
                chain,
                genesis,
                root,
                tx_id,
                &pins,
            )
            .map_err(|error| format!("payment finality verification failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string(&evidence).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "verify-blocks" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = verify_blocks(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("verify-blocks failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("block verification serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "verify-state" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = verify_state(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("verify-state failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("state verification serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "verify-governance" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let cobalt_mode = flag_value(flags, "--cobalt-mode")
                .unwrap_or("canonical")
                .to_string();
            let trust_graph_root = flag_value(flags, "--trust-graph-root").map(str::to_string);
            let report = verify_governance_with_options(GovernanceVerifyOptions {
                data_dir: PathBuf::from(data_dir),
                cobalt_mode,
                trust_graph_root,
            })
            .map_err(|error| format!("verify-governance failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("governance verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "verify-bridge" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = verify_bridge(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("verify-bridge failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("bridge verification serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "verify-mempool" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = verify_mempool(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("verify-mempool failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("mempool verification serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "verify-shielded" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = verify_shielded(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("verify-shielded failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("shielded verification serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "orchard-action" => {
            let apply = flag_present(flags, "--apply");
            if apply {
                require_direct_state_enabled("orchard-action --apply")?;
            }
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let report = verify_or_apply_orchard_action(OrchardActionOptions {
                data_dir: PathBuf::from(data_dir),
                action_file: PathBuf::from(action_file),
                apply,
            })
            .map_err(|error| format!("orchard-action failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("Orchard action report serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "orchard-operator-policy" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let privacy_enabled = flag_present(flags, "--privacy-enabled");
            let max_concurrent_verifiers = flag_value(flags, "--max-concurrent-verifiers")
                .unwrap_or("1")
                .parse::<usize>()
                .map_err(|_| "--max-concurrent-verifiers must be a usize".to_string())?;
            let verifier_timeout_ms = flag_value(flags, "--verifier-timeout-ms")
                .unwrap_or("30000")
                .parse::<u64>()
                .map_err(|_| "--verifier-timeout-ms must be a u64".to_string())?;
            let root_retention_roots = flag_value(flags, "--root-retention-roots")
                .unwrap_or("50000")
                .parse::<u64>()
                .map_err(|_| "--root-retention-roots must be a u64".to_string())?;
            let indexing_role = flag_value(flags, "--indexing-role")
                .unwrap_or("local")
                .to_string();
            let report = orchard_operator_policy(OrchardOperatorPolicyOptions {
                data_dir: PathBuf::from(data_dir),
                privacy_enabled,
                max_concurrent_verifiers,
                verifier_timeout_ms,
                root_retention_roots,
                indexing_role,
            })
            .map_err(|error| format!("orchard-operator-policy failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard operator policy serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-fee-resource-policy" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = orchard_fee_resource_policy(OrchardFeeResourcePolicyOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("orchard-fee-resource-policy failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard fee/resource policy serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-frontier-cache-warm" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = orchard_frontier_cache_warm(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("orchard-frontier-cache-warm failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard frontier cache warm serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-pool-report" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = orchard_pool_report(OrchardPoolReportOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("orchard-pool-report failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("Orchard pool report serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "orchard-output-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let recipient_address_raw_hex =
                flag_value(flags, "--recipient-address-raw-hex").map(str::to_string);
            let recipient_key_file = flag_value(flags, "--recipient-key-file").map(PathBuf::from);
            let recipient_view_key_file =
                flag_value(flags, "--recipient-view-key-file").map(PathBuf::from);
            let memo_hex = flag_value(flags, "--memo-hex").map(str::to_string);
            let value = flag_value(flags, "--value")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--value must be a u64".to_string())?;
            let fee = flag_value(flags, "--fee")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let report = create_orchard_output_action(OrchardOutputActionOptions {
                data_dir: PathBuf::from(data_dir),
                recipient_address_raw_hex,
                recipient_key_file,
                recipient_view_key_file,
                memo_hex,
                value,
                fee,
                action_file: PathBuf::from(action_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-output-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard output action report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-deposit-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let deposit_file =
                flag_value(flags, "--deposit-file").ok_or("missing --deposit-file")?;
            let key_file = flag_value(flags, "--key-file").map(PathBuf::from);
            let recipient_address_raw_hex =
                flag_value(flags, "--recipient-address-raw-hex").map(str::to_string);
            let recipient_key_file = flag_value(flags, "--recipient-key-file").map(PathBuf::from);
            let recipient_view_key_file =
                flag_value(flags, "--recipient-view-key-file").map(PathBuf::from);
            let memo_hex = flag_value(flags, "--memo-hex").map(str::to_string);
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let fee = flag_value(flags, "--fee")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let policy_id = flag_value(flags, "--policy-id").map(str::to_string);
            let disclosure_hash = flag_value(flags, "--disclosure-hash").map(str::to_string);
            let report = create_orchard_deposit_action(OrchardDepositActionOptions {
                data_dir: PathBuf::from(data_dir),
                key_file,
                recipient_address_raw_hex,
                recipient_key_file,
                recipient_view_key_file,
                memo_hex,
                amount,
                fee,
                policy_id,
                disclosure_hash,
                deposit_file: PathBuf::from(deposit_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-deposit-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard deposit action report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-ingress-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let asset_id = flag_value(flags, "--asset-id")
                .ok_or("missing --asset-id")?
                .to_string();
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let fee = flag_value(flags, "--fee")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let note_seed_hex = flag_value(flags, "--note-seed-hex").map(str::to_string);
            let encrypted_output_hex =
                flag_value(flags, "--encrypted-output-hex").map(str::to_string);
            let ingress_file =
                flag_value(flags, "--ingress-file").ok_or("missing --ingress-file")?;
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let report = create_asset_orchard_ingress(AssetOrchardIngressCreateOptions {
                data_dir: PathBuf::from(data_dir),
                key_file: PathBuf::from(key_file),
                asset_id,
                amount,
                fee,
                note_seed_hex,
                encrypted_output_hex,
                ingress_file: PathBuf::from(ingress_file),
                note_file: PathBuf::from(note_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("asset-orchard-ingress-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard ingress report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-egress-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?.to_string();
            let amount = flag_value(flags, "--amount")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--amount must be a u64".to_string())
                })
                .transpose()?;
            let egress_file = flag_value(flags, "--egress-file").ok_or("missing --egress-file")?;
            let report = create_asset_orchard_egress(AssetOrchardEgressCreateOptions {
                data_dir: PathBuf::from(data_dir),
                note_file: PathBuf::from(note_file),
                to,
                amount,
                egress_file: PathBuf::from(egress_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("asset-orchard-egress-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard egress report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-private-egress-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?.to_string();
            let asset_id = flag_value(flags, "--asset-id").map(str::to_string);
            let amount = flag_value(flags, "--amount")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--amount must be a u64".to_string())
                })
                .transpose()?;
            let fee = flag_value(flags, "--fee")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let policy_id = flag_value(flags, "--policy-id")
                .ok_or("missing --policy-id")?
                .to_string();
            let disclosure_hash = flag_value(flags, "--disclosure-hash")
                .ok_or("missing --disclosure-hash")?
                .to_string();
            let egress_file = flag_value(flags, "--egress-file").ok_or("missing --egress-file")?;
            let pending_output_commitments = flag_value(flags, "--pending-output-commitments")
                .filter(|value| !value.is_empty())
                .map(|value| value.split(',').map(str::to_string).collect())
                .unwrap_or_default();
            let report = postfiat_node::create_asset_orchard_private_egress_with_association(
                AssetOrchardPrivateEgressCreateOptions {
                    data_dir: PathBuf::from(data_dir),
                    note_file: PathBuf::from(note_file),
                    to,
                    asset_id,
                    amount,
                    fee,
                    policy_id,
                    disclosure_hash,
                    pending_output_commitments,
                    egress_file: PathBuf::from(egress_file),
                    overwrite: flag_present(flags, "--overwrite"),
                },
                flag_value(flags, "--association-file").map(PathBuf::from),
            )
            .map_err(|error| format!("asset-orchard-private-egress-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard private egress report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-private-primary-issue-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let output_note_seed_hex = flag_value(flags, "--output-note-seed-hex")
                .ok_or("missing --output-note-seed-hex")?
                .to_string();
            let output_note_file =
                flag_value(flags, "--output-note-file").ok_or("missing --output-note-file")?;
            let route_id = flag_value(flags, "--route-id")
                .ok_or("missing --route-id")?
                .to_string();
            let subscriber = flag_value(flags, "--subscriber")
                .ok_or("missing --subscriber")?
                .to_string();
            let ethereum_recipient = flag_value(flags, "--ethereum-recipient")
                .ok_or("missing --ethereum-recipient")?
                .to_string();
            let reservation_id = flag_value(flags, "--reservation-id")
                .ok_or("missing --reservation-id")?
                .to_string();
            let subscription_nonce = flag_value(flags, "--subscription-nonce")
                .ok_or("missing --subscription-nonce")?
                .to_string();
            let mint_amount_atoms = flag_value(flags, "--mint-amount-atoms")
                .ok_or("missing --mint-amount-atoms")?
                .parse::<u64>()
                .map_err(|_| "--mint-amount-atoms must be a u64".to_string())?;
            let settlement_value_atoms = flag_value(flags, "--settlement-value-atoms")
                .ok_or("missing --settlement-value-atoms")?
                .parse::<u64>()
                .map_err(|_| "--settlement-value-atoms must be a u64".to_string())?;
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let pending_output_commitments = flag_value(flags, "--pending-output-commitments")
                .filter(|value| !value.is_empty())
                .map(|value| value.split(',').map(str::to_string).collect())
                .unwrap_or_default();
            let report = create_asset_orchard_private_primary_issue(
                AssetOrchardPrivatePrimaryIssueCreateOptions {
                    data_dir: PathBuf::from(data_dir),
                    note_file: PathBuf::from(note_file),
                    output_note_seed_hex,
                    output_note_file: PathBuf::from(output_note_file),
                    route_id,
                    subscriber,
                    ethereum_recipient,
                    reservation_id,
                    subscription_nonce,
                    mint_amount_atoms,
                    settlement_value_atoms,
                    expires_at_height,
                    pending_output_commitments,
                    action_file: PathBuf::from(action_file),
                    overwrite: flag_present(flags, "--overwrite"),
                },
            )
            .map_err(|error| {
                format!("asset-orchard-private-primary-issue-create failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard private-primary report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-private-primary-redeem-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let output_note_seed_hex = flag_value(flags, "--output-note-seed-hex")
                .ok_or("missing --output-note-seed-hex")?
                .to_string();
            let output_note_file =
                flag_value(flags, "--output-note-file").ok_or("missing --output-note-file")?;
            let route_id = flag_value(flags, "--route-id")
                .ok_or("missing --route-id")?
                .to_string();
            let owner = flag_value(flags, "--owner")
                .ok_or("missing --owner")?
                .to_string();
            let settlement_recipient = flag_value(flags, "--settlement-recipient")
                .ok_or("missing --settlement-recipient")?
                .to_string();
            let redemption_id = flag_value(flags, "--redemption-id")
                .ok_or("missing --redemption-id")?
                .to_string();
            let redemption_nonce = flag_value(flags, "--redemption-nonce")
                .ok_or("missing --redemption-nonce")?
                .to_string();
            let nav_amount_atoms = flag_value(flags, "--nav-amount-atoms")
                .ok_or("missing --nav-amount-atoms")?
                .parse::<u64>()
                .map_err(|_| "--nav-amount-atoms must be a u64".to_string())?;
            let settlement_output_atoms = flag_value(flags, "--settlement-output-atoms")
                .ok_or("missing --settlement-output-atoms")?
                .parse::<u64>()
                .map_err(|_| "--settlement-output-atoms must be a u64".to_string())?;
            let expires_at_height = flag_value(flags, "--expires-at-height")
                .ok_or("missing --expires-at-height")?
                .parse::<u64>()
                .map_err(|_| "--expires-at-height must be a u64".to_string())?;
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let pending_output_commitments = flag_value(flags, "--pending-output-commitments")
                .filter(|value| !value.is_empty())
                .map(|value| value.split(',').map(str::to_string).collect())
                .unwrap_or_default();
            let report = create_asset_orchard_private_primary_redeem(
                AssetOrchardPrivatePrimaryRedeemCreateOptions {
                    data_dir: PathBuf::from(data_dir),
                    note_file: PathBuf::from(note_file),
                    output_note_seed_hex,
                    output_note_file: PathBuf::from(output_note_file),
                    route_id,
                    owner,
                    settlement_recipient,
                    redemption_id,
                    redemption_nonce,
                    nav_amount_atoms,
                    settlement_output_atoms,
                    expires_at_height,
                    pending_output_commitments,
                    action_file: PathBuf::from(action_file),
                    overwrite: flag_present(flags, "--overwrite"),
                },
            )
            .map_err(|error| {
                format!("asset-orchard-private-primary-redeem-create failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard private-primary redeem report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-note-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let report = asset_orchard_note_status(AssetOrchardNoteStatusOptions {
                data_dir: PathBuf::from(data_dir),
                note_file: PathBuf::from(note_file),
            })
            .map_err(|error| format!("asset-orchard-note-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard note status report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-scan" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_seed_hex = flag_value(flags, "--note-seed-hex")
                .ok_or("missing --note-seed-hex")?
                .to_string();
            let note_file = flag_value(flags, "--note-file").ok_or("missing --note-file")?;
            let report = asset_orchard_scan(AssetOrchardScanOptions {
                data_dir: PathBuf::from(data_dir),
                note_seed_hex,
                note_file: PathBuf::from(note_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("asset-orchard-scan failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard scan report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-swap-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let input_note_file_a =
                flag_value(flags, "--input-note-file-a").ok_or("missing --input-note-file-a")?;
            let input_note_file_b =
                flag_value(flags, "--input-note-file-b").ok_or("missing --input-note-file-b")?;
            let output_note_seed_hex_a = flag_value(flags, "--output-note-seed-hex-a")
                .ok_or("missing --output-note-seed-hex-a")?
                .to_string();
            let output_note_seed_hex_b = flag_value(flags, "--output-note-seed-hex-b")
                .ok_or("missing --output-note-seed-hex-b")?
                .to_string();
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let pricing_claim_file =
                flag_value(flags, "--pricing-claim-file").ok_or("missing --pricing-claim-file")?;
            let output_note_file_a =
                flag_value(flags, "--output-note-file-a").ok_or("missing --output-note-file-a")?;
            let output_note_file_b =
                flag_value(flags, "--output-note-file-b").ok_or("missing --output-note-file-b")?;
            let report = create_asset_orchard_swap_action(AssetOrchardSwapCreateOptions {
                data_dir: PathBuf::from(data_dir),
                input_note_files: [
                    PathBuf::from(input_note_file_a),
                    PathBuf::from(input_note_file_b),
                ],
                output_note_seed_hexes: [output_note_seed_hex_a, output_note_seed_hex_b],
                pricing_claim_file: PathBuf::from(pricing_claim_file),
                action_file: PathBuf::from(action_file),
                output_note_files: [
                    PathBuf::from(output_note_file_a),
                    PathBuf::from(output_note_file_b),
                ],
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("asset-orchard-swap-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard swap create report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "asset-orchard-swap-live-round" => {
            let total_start = Instant::now();
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let topology_file =
                PathBuf::from(flag_value(flags, "--topology").ok_or("missing --topology")?);
            let input_note_file_a =
                flag_value(flags, "--input-note-file-a").ok_or("missing --input-note-file-a")?;
            let input_note_file_b =
                flag_value(flags, "--input-note-file-b").ok_or("missing --input-note-file-b")?;
            let output_note_seed_hex_a = flag_value(flags, "--output-note-seed-hex-a")
                .ok_or("missing --output-note-seed-hex-a")?
                .to_string();
            let output_note_seed_hex_b = flag_value(flags, "--output-note-seed-hex-b")
                .ok_or("missing --output-note-seed-hex-b")?
                .to_string();
            let action_file =
                PathBuf::from(flag_value(flags, "--action-file").ok_or("missing --action-file")?);
            let pricing_claim_file = PathBuf::from(
                flag_value(flags, "--pricing-claim-file").ok_or("missing --pricing-claim-file")?,
            );
            let output_note_file_a = PathBuf::from(
                flag_value(flags, "--output-note-file-a").ok_or("missing --output-note-file-a")?,
            );
            let output_note_file_b = PathBuf::from(
                flag_value(flags, "--output-note-file-b").ok_or("missing --output-note-file-b")?,
            );
            let batch_file =
                PathBuf::from(flag_value(flags, "--batch-file").ok_or("missing --batch-file")?);
            let key_file =
                PathBuf::from(flag_value(flags, "--key-file").ok_or("missing --key-file")?);
            let proposal_key_file = flag_value(flags, "--proposal-key-file")
                .map(PathBuf::from)
                .or_else(|| Some(key_file.clone()));
            let require_local_proposer = flag_present(flags, "--require-local-proposer");
            let require_signed_proposal = !flag_present(flags, "--allow-unsigned-proposal");
            let allow_peer_failures = flag_present(flags, "--allow-peer-failures");
            let quorum_early_full_propagation =
                flag_present(flags, "--quorum-early-full-propagation");
            let local_apply_before_certified_send =
                flag_present(flags, "--local-apply-before-certified-send");
            let defer_certified_sends = flag_present(flags, "--defer-certified-sends");
            let artifact_dir =
                PathBuf::from(flag_value(flags, "--artifact-dir").ok_or("missing --artifact-dir")?);
            let block_height = flag_value(flags, "--height")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--height must be a u64".to_string())
                })
                .transpose()?;
            let view = flag_value(flags, "--view")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--view must be a u64".to_string())
                })
                .transpose()?;
            let timeout_certificate_file =
                flag_value(flags, "--timeout-certificate-file").map(PathBuf::from);
            let timeout_ms = flag_value(flags, "--timeout-ms")
                .unwrap_or("5000")
                .parse::<u64>()
                .map_err(|_| "--timeout-ms must be a u64".to_string())?;
            let send_retries = flag_value(flags, "--send-retries")
                .unwrap_or("0")
                .parse::<usize>()
                .map_err(|_| "--send-retries must be a usize".to_string())?;
            let retry_backoff_ms = flag_value(flags, "--retry-backoff-ms")
                .unwrap_or("250")
                .parse::<u64>()
                .map_err(|_| "--retry-backoff-ms must be a u64".to_string())?;
            let report_file = flag_value(flags, "--report-file").map(PathBuf::from);
            let prewarm_prover_cache = !flag_present(flags, "--no-prewarm-prover-cache");
            let prewarm_ready_file = flag_value(flags, "--prewarm-ready-file").map(PathBuf::from);
            let start_signal_file = flag_value(flags, "--start-signal-file").map(PathBuf::from);
            let start_signal_timeout_ms = flag_value(flags, "--start-signal-timeout-ms")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--start-signal-timeout-ms must be a u64".to_string())?;

            let prewarm_prover_cache_ms = if prewarm_prover_cache {
                let prewarm_start = Instant::now();
                let (_, _, sound_circuits_active) =
                    postfiat_node::sound_circuits_v1_state_for_next_block_in_data_dir(&data_dir)
                        .map_err(|error| {
                            format!(
                                "AssetOrchard sound-circuits state read failed for prewarm: {error}"
                            )
                        })?;
                AssetOrchardSwapProvingKey::cached_for_cutover(sound_circuits_active).map_err(
                    |error| format!("AssetOrchard swap proving-key prewarm failed: {error}"),
                )?;
                if sound_circuits_active {
                    AssetOrchardSwapVerifyingKey::cached().map_err(|error| {
                        format!("AssetOrchard swap verifying-key prewarm failed: {error}")
                    })?;
                } else {
                    AssetOrchardSwapVerifyingKey::cached_for_pre_cutover().map_err(|error| {
                        format!(
                            "AssetOrchard pre-cutover swap verifying-key prewarm failed: {error}"
                        )
                    })?;
                }
                Some(monotonic_elapsed_ms(prewarm_start))
            } else {
                None
            };

            if let Some(path) = prewarm_ready_file.as_ref() {
                write_json_file(
                    path,
                    &serde_json::json!({
                        "schema": "postfiat-asset-orchard-swap-live-round-prewarm-ready-v1",
                        "prewarm_prover_cache": prewarm_prover_cache,
                        "prewarm_prover_cache_ms": prewarm_prover_cache_ms,
                    }),
                )?;
            }
            if let Some(path) = start_signal_file.as_ref() {
                wait_for_asset_orchard_swap_start_signal(path, start_signal_timeout_ms)?;
            }

            let swap_create_start = Instant::now();
            let (swap_create, verified_action) =
                create_asset_orchard_swap_action_verified(AssetOrchardSwapCreateOptions {
                    data_dir: data_dir.clone(),
                    input_note_files: [
                        PathBuf::from(input_note_file_a),
                        PathBuf::from(input_note_file_b),
                    ],
                    output_note_seed_hexes: [output_note_seed_hex_a, output_note_seed_hex_b],
                    pricing_claim_file,
                    action_file: action_file.clone(),
                    output_note_files: [output_note_file_a.clone(), output_note_file_b.clone()],
                    overwrite: flag_present(flags, "--overwrite"),
                })
                .map_err(|error| {
                    format!("asset-orchard-swap-live-round action create failed: {error}")
                })?;
            let swap_create_ms = monotonic_elapsed_ms(swap_create_start);

            let batch_wrap_start = Instant::now();
            let batch =
                postfiat_node::create_verified_asset_orchard_swap_action_batch_with_relayer(
                    data_dir.clone(),
                    &verified_action,
                    batch_file.clone(),
                    flag_value(flags, "--relayer-key-file").map(PathBuf::from),
                )
                .map_err(|error| {
                    format!("asset-orchard-swap-live-round batch create failed: {error}")
                })?;
            let batch_wrap_ms = monotonic_elapsed_ms(batch_wrap_start);

            let transport_start = Instant::now();
            let transport =
                transport_peer_certified_batch_round(TransportPeerCertifiedBatchRoundOptions {
                    data_dir: data_dir.clone(),
                    topology_file: topology_file.clone(),
                    batch_kind: Some("shielded".to_string()),
                    batch_file: batch_file.clone(),
                    key_file,
                    proposal_key_file,
                    require_local_proposer,
                    require_signed_proposal,
                    allow_peer_failures,
                    quorum_early_full_propagation,
                    artifact_dir: artifact_dir.clone(),
                    block_height,
                    view,
                    timeout_certificate_file,
                    timeout_ms,
                    send_retries,
                    retry_backoff_ms,
                    vote_phase_deadline_ms: PEER_VOTE_PHASE_DEADLINE_MS,
                    local_apply_before_certified_send,
                    defer_certified_sends,
                    commit_processed_dir: None,
                    required_parent: None,
                })?;
            let transport_ms = monotonic_elapsed_ms(transport_start);
            let round_ok = transport.round_ok;

            let report = AssetOrchardSwapLiveRoundReport {
                schema: "postfiat-asset-orchard-swap-live-round-v1".to_string(),
                data_dir: data_dir.display().to_string(),
                topology_file: topology_file.display().to_string(),
                action_file: action_file.display().to_string(),
                batch_file: batch_file.display().to_string(),
                output_note_files: [
                    output_note_file_a.display().to_string(),
                    output_note_file_b.display().to_string(),
                ],
                artifact_dir: artifact_dir.display().to_string(),
                prewarm_prover_cache,
                duplicate_local_verification_skipped: true,
                swap_create,
                batch_id: batch.batch_id,
                batch_action_count: batch.actions.len(),
                transport,
                timings: AssetOrchardSwapLiveRoundTimingReport {
                    total_ms: monotonic_elapsed_ms(total_start),
                    prewarm_prover_cache_ms,
                    swap_create_ms,
                    batch_wrap_ms,
                    transport_ms,
                },
                report_file: report_file.as_ref().map(|path| path.display().to_string()),
                round_ok,
            };
            if let Some(path) = report_file.as_ref() {
                write_json_file(path, &report)?;
            }
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("AssetOrchard swap live round report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-spend-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let spending_key_hex = flag_value(flags, "--spending-key-hex").map(str::to_string);
            let key_file = flag_value(flags, "--key-file").map(PathBuf::from);
            let input_output_index = flag_value(flags, "--input-output-index")
                .ok_or("missing --input-output-index")?
                .parse::<usize>()
                .map_err(|_| "--input-output-index must be a usize".to_string())?;
            let amount = flag_value(flags, "--amount")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--amount must be a u64".to_string())
                })
                .transpose()?;
            let recipient_address_raw_hex =
                flag_value(flags, "--recipient-address-raw-hex").map(str::to_string);
            let recipient_key_file = flag_value(flags, "--recipient-key-file").map(PathBuf::from);
            let recipient_view_key_file =
                flag_value(flags, "--recipient-view-key-file").map(PathBuf::from);
            let change_address_raw_hex =
                flag_value(flags, "--change-recipient-address-raw-hex").map(str::to_string);
            let change_key_file =
                flag_value(flags, "--change-recipient-key-file").map(PathBuf::from);
            let change_view_key_file =
                flag_value(flags, "--change-recipient-view-key-file").map(PathBuf::from);
            let memo_hex = flag_value(flags, "--memo-hex").map(str::to_string);
            let fee = flag_value(flags, "--fee")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let report = create_orchard_spend_action(OrchardSpendActionOptions {
                data_dir: PathBuf::from(data_dir),
                spending_key_hex,
                key_file,
                input_output_index,
                amount,
                recipient_address_raw_hex,
                recipient_key_file,
                recipient_view_key_file,
                change_address_raw_hex,
                change_key_file,
                change_view_key_file,
                memo_hex,
                fee,
                action_file: PathBuf::from(action_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-spend-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard spend action report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-withdraw-create" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let spending_key_hex = flag_value(flags, "--spending-key-hex").map(str::to_string);
            let key_file = flag_value(flags, "--key-file").map(PathBuf::from);
            let input_output_index = flag_value(flags, "--input-output-index")
                .ok_or("missing --input-output-index")?
                .parse::<usize>()
                .map_err(|_| "--input-output-index must be a usize".to_string())?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let change_address_raw_hex =
                flag_value(flags, "--change-recipient-address-raw-hex").map(str::to_string);
            let change_key_file =
                flag_value(flags, "--change-recipient-key-file").map(PathBuf::from);
            let change_view_key_file =
                flag_value(flags, "--change-recipient-view-key-file").map(PathBuf::from);
            let memo_hex = flag_value(flags, "--memo-hex").map(str::to_string);
            let fee = flag_value(flags, "--fee")
                .unwrap_or("0")
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let policy_id = flag_value(flags, "--policy-id").map(str::to_string);
            let disclosure_hash = flag_value(flags, "--disclosure-hash").map(str::to_string);
            let report = create_orchard_withdraw_action(OrchardWithdrawActionOptions {
                data_dir: PathBuf::from(data_dir),
                spending_key_hex,
                key_file,
                input_output_index,
                to: to.to_string(),
                amount,
                change_address_raw_hex,
                change_key_file,
                change_view_key_file,
                memo_hex,
                fee,
                policy_id,
                disclosure_hash,
                action_file: PathBuf::from(action_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-withdraw-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard withdraw action report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-keygen" => {
            let master_seed_hex = required_secret_flag(
                flags,
                "--master-seed-hex",
                "--master-seed-hex-file",
                "Orchard wallet master seed",
            )?;
            let account_index = flag_value(flags, "--account-index")
                .unwrap_or("0")
                .parse::<u32>()
                .map_err(|_| "--account-index must be a u32".to_string())?;
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let report = orchard_wallet_keygen(OrchardWalletKeygenOptions {
                master_seed_hex: master_seed_hex.to_string(),
                account_index,
                key_file: PathBuf::from(key_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-keygen failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("Orchard key report serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "orchard-view-key-export" => {
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let view_key_file =
                flag_value(flags, "--view-key-file").ok_or("missing --view-key-file")?;
            let report = orchard_view_key_export(OrchardViewKeyExportOptions {
                key_file: PathBuf::from(key_file),
                view_key_file: PathBuf::from(view_key_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-view-key-export failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard view-key report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-scan" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let spending_key_hex = flag_value(flags, "--spending-key-hex").map(str::to_string);
            let key_file = flag_value(flags, "--key-file").map(PathBuf::from);
            let view_key_file = flag_value(flags, "--view-key-file").map(PathBuf::from);
            let report = orchard_wallet_scan(OrchardWalletScanOptions {
                data_dir: PathBuf::from(data_dir),
                spending_key_hex,
                key_file,
                view_key_file,
            })
            .map_err(|error| format!("orchard-scan failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("Orchard scan report serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "orchard-disclose" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let spending_key_hex = flag_value(flags, "--spending-key-hex").map(str::to_string);
            let key_file = flag_value(flags, "--key-file").map(PathBuf::from);
            let view_key_file = flag_value(flags, "--view-key-file").map(PathBuf::from);
            let output_index = flag_value(flags, "--output-index")
                .ok_or("missing --output-index")?
                .parse::<usize>()
                .map_err(|_| "--output-index must be a usize".to_string())?;
            let packet_file = flag_value(flags, "--packet-file").ok_or("missing --packet-file")?;
            let packet = orchard_disclosure_packet(OrchardDisclosureOptions {
                data_dir: PathBuf::from(data_dir),
                spending_key_hex,
                key_file,
                view_key_file,
                output_index,
                packet_file: PathBuf::from(packet_file),
                overwrite: flag_present(flags, "--overwrite"),
            })
            .map_err(|error| format!("orchard-disclose failed: {error}"))?;
            let json = serde_json::to_string_pretty(&packet).map_err(|error| {
                format!("Orchard disclosure packet serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "orchard-disclosure-verify" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let packet_file = flag_value(flags, "--packet-file").ok_or("missing --packet-file")?;
            let report = orchard_disclosure_verify(OrchardDisclosureVerifyOptions {
                data_dir: PathBuf::from(data_dir),
                packet_file: PathBuf::from(packet_file),
            })
            .map_err(|error| format!("orchard-disclosure-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("Orchard disclosure verify report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-mint" => {
            require_direct_state_enabled("shield-mint")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let owner = flag_value(flags, "--owner").ok_or("missing --owner")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let asset_id = flag_value(flags, "--asset-id").unwrap_or(DEFAULT_SHIELDED_ASSET_ID);
            let memo = flag_value(flags, "--memo").unwrap_or("");
            let note = shield_mint(ShieldMintOptions {
                data_dir: PathBuf::from(data_dir),
                owner: owner.to_string(),
                asset_id: asset_id.to_string(),
                amount,
                memo: memo.to_string(),
            })
            .map_err(|error| format!("shield-mint failed: {error}"))?;
            let json = serde_json::to_string_pretty(&note)
                .map_err(|error| format!("note serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-spend" => {
            require_direct_state_enabled("shield-spend")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let memo = flag_value(flags, "--memo").unwrap_or("");
            let result = shield_spend(ShieldSpendOptions {
                data_dir: PathBuf::from(data_dir),
                note_id: note_id.to_string(),
                to: to.to_string(),
                amount,
                memo: memo.to_string(),
            })
            .map_err(|error| format!("shield-spend failed: {error}"))?;
            let json = serde_json::to_string_pretty(&result)
                .map_err(|error| format!("spend serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-mint" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let owner = flag_value(flags, "--owner").ok_or("missing --owner")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let asset_id = flag_value(flags, "--asset-id").unwrap_or(DEFAULT_SHIELDED_ASSET_ID);
            let memo = flag_value(flags, "--memo").unwrap_or("");
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_shielded_mint_batch(ShieldMintBatchOptions {
                data_dir: PathBuf::from(data_dir),
                owner: owner.to_string(),
                asset_id: asset_id.to_string(),
                amount,
                memo: memo.to_string(),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-mint failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("shielded batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-spend" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let memo = flag_value(flags, "--memo").unwrap_or("");
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_shielded_spend_batch(ShieldSpendBatchOptions {
                data_dir: PathBuf::from(data_dir),
                note_id: note_id.to_string(),
                to: to.to_string(),
                amount,
                memo: memo.to_string(),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-spend failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("shielded batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-migrate" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            let target_pool = flag_value(flags, "--target-pool").ok_or("missing --target-pool")?;
            let memo = flag_value(flags, "--memo").unwrap_or("");
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_shielded_migrate_batch(ShieldMigrateBatchOptions {
                data_dir: PathBuf::from(data_dir),
                note_id: note_id.to_string(),
                target_pool: target_pool.to_string(),
                memo: memo.to_string(),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-migrate failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("shielded batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-orchard" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_orchard_action_batch(OrchardActionBatchOptions {
                data_dir: PathBuf::from(data_dir),
                action_file: PathBuf::from(action_file),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-orchard failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("Orchard shielded batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-orchard-deposit" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let deposit_file =
                flag_value(flags, "--deposit-file").ok_or("missing --deposit-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_orchard_deposit_action_batch(OrchardDepositActionBatchOptions {
                data_dir: PathBuf::from(data_dir),
                deposit_file: PathBuf::from(deposit_file),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-orchard-deposit failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("Orchard deposit shielded batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-asset-orchard-ingress" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let ingress_file =
                flag_value(flags, "--ingress-file").ok_or("missing --ingress-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_asset_orchard_ingress_batch(AssetOrchardIngressBatchOptions {
                data_dir: PathBuf::from(data_dir),
                ingress_file: PathBuf::from(ingress_file),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-asset-orchard-ingress failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("AssetOrchard ingress shielded batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-asset-orchard-egress" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let egress_file = flag_value(flags, "--egress-file").ok_or("missing --egress-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_asset_orchard_egress_batch(AssetOrchardEgressBatchOptions {
                data_dir: PathBuf::from(data_dir),
                egress_file: PathBuf::from(egress_file),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-asset-orchard-egress failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("AssetOrchard egress shielded batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-asset-orchard-private-egress" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let egress_file = flag_value(flags, "--egress-file").ok_or("missing --egress-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch =
                create_asset_orchard_private_egress_batch(AssetOrchardPrivateEgressBatchOptions {
                    data_dir: PathBuf::from(data_dir),
                    egress_file: PathBuf::from(egress_file),
                    batch_file: PathBuf::from(batch_file),
                })
                .map_err(|error| {
                    format!("shield-batch-asset-orchard-private-egress failed: {error}")
                })?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("AssetOrchard private egress shielded batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-asset-orchard-private-primary-issue" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_asset_orchard_private_primary_issue_batch(
                AssetOrchardPrivatePrimaryIssueBatchOptions {
                    data_dir: PathBuf::from(data_dir),
                    action_file: PathBuf::from(action_file),
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("shield-batch-asset-orchard-private-primary-issue failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("AssetOrchard private-primary batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-asset-orchard-private-primary-redeem" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_asset_orchard_private_primary_redeem_batch(
                AssetOrchardPrivatePrimaryRedeemBatchOptions {
                    data_dir: PathBuf::from(data_dir),
                    action_file: PathBuf::from(action_file),
                    batch_file: PathBuf::from(batch_file),
                },
            )
            .map_err(|error| {
                format!("shield-batch-asset-orchard-private-primary-redeem failed: {error}")
            })?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("AssetOrchard private-primary redeem batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-orchard-withdraw" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let action_file = flag_value(flags, "--action-file").ok_or("missing --action-file")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let fee = flag_value(flags, "--fee")
                .ok_or("missing --fee")?
                .parse::<u64>()
                .map_err(|_| "--fee must be a u64".to_string())?;
            let policy_id = flag_value(flags, "--policy-id").map(str::to_string);
            let disclosure_hash = flag_value(flags, "--disclosure-hash").map(str::to_string);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_orchard_withdraw_action_batch(OrchardWithdrawActionBatchOptions {
                data_dir: PathBuf::from(data_dir),
                action_file: PathBuf::from(action_file),
                to: to.to_string(),
                amount,
                fee,
                policy_id,
                disclosure_hash,
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-orchard-withdraw failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("Orchard withdraw shielded batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-swap" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let swap_file = flag_value(flags, "--swap-file").ok_or("missing --swap-file")?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let options = ShieldedSwapActionBatchOptions {
                data_dir: PathBuf::from(data_dir),
                swap_file: PathBuf::from(swap_file),
                batch_file: PathBuf::from(batch_file),
            };
            let batch = match flag_value(flags, "--relayer-key-file") {
                Some(path) => {
                    postfiat_node::create_sponsored_swap_batch(options, PathBuf::from(path))
                }
                None => create_shielded_swap_action_batch(options),
            }
            .map_err(|error| format!("shield-batch-swap failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("ShieldedSwap batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-atomic" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let source_batch_files =
                flag_value(flags, "--source-batch-files").ok_or("missing --source-batch-files")?;
            let source_batch_files = source_batch_files
                .split(',')
                .filter(|path| !path.is_empty())
                .map(PathBuf::from)
                .collect::<Vec<_>>();
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_shielded_atomic_batch(ShieldedAtomicBatchOptions {
                data_dir: PathBuf::from(data_dir),
                source_batch_files,
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-atomic failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("shielded atomic batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-simulate" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let report = simulate_shielded_batch(ShieldedBatchSimulateOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-simulate failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("shielded batch simulation serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "shield-batch-conformance" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let prefix_batch_files = flag_value(flags, "--prefix-batch-files")
                .map(|value| {
                    value
                        .split(',')
                        .filter(|path| !path.is_empty())
                        .map(PathBuf::from)
                        .collect()
                })
                .unwrap_or_default();
            let report = conformance_shielded_batch(ShieldedBatchConformanceOptions {
                data_dir: PathBuf::from(data_dir),
                prefix_batch_files,
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("shield-batch-conformance failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("shielded batch conformance serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "apply-shield-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let certificate_file = flag_value(flags, "--certificate-file").map(PathBuf::from);
            let receipts = apply_shielded_batch(ApplyBatchOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
                certificate_file,
            })
            .map_err(|error| format!("apply-shield-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&receipts)
                .map_err(|error| format!("receipt serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-scan" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let owner = flag_value(flags, "--owner").ok_or("missing --owner")?;
            let notes = shield_scan(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                owner,
            )
            .map_err(|error| format!("shield-scan failed: {error}"))?;
            let json = serde_json::to_string_pretty(&notes)
                .map_err(|error| format!("scan serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-disclose" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let note_id = flag_value(flags, "--note-id").ok_or("missing --note-id")?;
            let disclosure = shield_disclose(
                NodeOptions {
                    data_dir: PathBuf::from(data_dir),
                },
                note_id,
            )
            .map_err(|error| format!("shield-disclose failed: {error}"))?;
            let json = serde_json::to_string_pretty(&disclosure)
                .map_err(|error| format!("disclosure serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-turnstile" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let summary = shield_turnstile(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("shield-turnstile failed: {error}"))?;
            let json = serde_json::to_string_pretty(&summary)
                .map_err(|error| format!("turnstile serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "shield-root" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let root = shielded_tree_root(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("shield-root failed: {error}"))?;
            println!("{root}");
            Ok(())
        }
        "bridge-domain" => {
            require_direct_state_enabled("bridge-domain")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let name = flag_value(flags, "--name").unwrap_or("Local Simulation");
            let source_chain = flag_value(flags, "--source-chain").unwrap_or(domain_id);
            let target_chain = flag_value(flags, "--target-chain").unwrap_or(DEFAULT_CHAIN_ID);
            let bridge_id = flag_value(flags, "--bridge-id").unwrap_or(domain_id);
            let door_account = flag_value(flags, "--door-account")
                .map(str::to_string)
                .unwrap_or_else(|| format!("door:{domain_id}"));
            let inbound_cap = flag_value(flags, "--inbound-cap")
                .ok_or("missing --inbound-cap")?
                .parse::<u64>()
                .map_err(|_| "--inbound-cap must be a u64".to_string())?;
            let outbound_cap = flag_value(flags, "--outbound-cap")
                .ok_or("missing --outbound-cap")?
                .parse::<u64>()
                .map_err(|_| "--outbound-cap must be a u64".to_string())?;
            let domain = bridge_upsert_domain(BridgeDomainOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                name: name.to_string(),
                source_chain: source_chain.to_string(),
                target_chain: target_chain.to_string(),
                bridge_id: bridge_id.to_string(),
                door_account,
                inbound_cap,
                outbound_cap,
            })
            .map_err(|error| format!("bridge-domain failed: {error}"))?;
            let json = serde_json::to_string_pretty(&domain)
                .map_err(|error| format!("bridge domain serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-transfer" => {
            require_direct_state_enabled("bridge-transfer")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let direction = flag_value(flags, "--direction").unwrap_or(BRIDGE_DIRECTION_INBOUND);
            let from = flag_value(flags, "--from").ok_or("missing --from")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let asset_id = flag_value(flags, "--asset-id").unwrap_or(DEFAULT_SHIELDED_ASSET_ID);
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let witness_id = flag_value(flags, "--witness-id").ok_or("missing --witness-id")?;
            let witness_epoch = parse_optional_u32_flag(flags, "--witness-epoch")?;
            let witness_signer =
                flag_value(flags, "--witness-signer").unwrap_or(DEFAULT_BRIDGE_WITNESS_SIGNER);
            let transfer = bridge_transfer(BridgeTransferOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                direction: direction.to_string(),
                from: from.to_string(),
                to: to.to_string(),
                asset_id: asset_id.to_string(),
                amount,
                witness_id: witness_id.to_string(),
                witness_epoch,
                witness_signer: witness_signer.to_string(),
            })
            .map_err(|error| format!("bridge-transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&transfer)
                .map_err(|error| format!("bridge transfer serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-pause" => {
            require_direct_state_enabled("bridge-pause")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let domain = bridge_pause(BridgePauseOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                paused: true,
            })
            .map_err(|error| format!("bridge-pause failed: {error}"))?;
            let json = serde_json::to_string_pretty(&domain)
                .map_err(|error| format!("bridge domain serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-resume" => {
            require_direct_state_enabled("bridge-resume")?;
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let domain = bridge_pause(BridgePauseOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                paused: false,
            })
            .map_err(|error| format!("bridge-resume failed: {error}"))?;
            let json = serde_json::to_string_pretty(&domain)
                .map_err(|error| format!("bridge domain serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-status" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let bridge = bridge_state(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("bridge-status failed: {error}"))?;
            let json = serde_json::to_string_pretty(&bridge)
                .map_err(|error| format!("bridge serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-batch-domain" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let name = flag_value(flags, "--name").unwrap_or("Local Simulation");
            let source_chain = flag_value(flags, "--source-chain").unwrap_or(domain_id);
            let target_chain = flag_value(flags, "--target-chain").unwrap_or(DEFAULT_CHAIN_ID);
            let bridge_id = flag_value(flags, "--bridge-id").unwrap_or(domain_id);
            let door_account = flag_value(flags, "--door-account")
                .map(str::to_string)
                .unwrap_or_else(|| format!("door:{domain_id}"));
            let inbound_cap = flag_value(flags, "--inbound-cap")
                .ok_or("missing --inbound-cap")?
                .parse::<u64>()
                .map_err(|_| "--inbound-cap must be a u64".to_string())?;
            let outbound_cap = flag_value(flags, "--outbound-cap")
                .ok_or("missing --outbound-cap")?
                .parse::<u64>()
                .map_err(|_| "--outbound-cap must be a u64".to_string())?;
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_bridge_domain_batch(BridgeDomainBatchOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                name: name.to_string(),
                source_chain: source_chain.to_string(),
                target_chain: target_chain.to_string(),
                bridge_id: bridge_id.to_string(),
                door_account,
                inbound_cap,
                outbound_cap,
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("bridge-batch-domain failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("bridge batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-batch-transfer" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let direction = flag_value(flags, "--direction").unwrap_or(BRIDGE_DIRECTION_INBOUND);
            let from = flag_value(flags, "--from").ok_or("missing --from")?;
            let to = flag_value(flags, "--to").ok_or("missing --to")?;
            let asset_id = flag_value(flags, "--asset-id").unwrap_or(DEFAULT_SHIELDED_ASSET_ID);
            let amount = flag_value(flags, "--amount")
                .ok_or("missing --amount")?
                .parse::<u64>()
                .map_err(|_| "--amount must be a u64".to_string())?;
            let witness_id = flag_value(flags, "--witness-id").ok_or("missing --witness-id")?;
            let witness_epoch = parse_optional_u32_flag(flags, "--witness-epoch")?;
            let witness_signer =
                flag_value(flags, "--witness-signer").unwrap_or(DEFAULT_BRIDGE_WITNESS_SIGNER);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_bridge_transfer_batch(BridgeTransferBatchOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                direction: direction.to_string(),
                from: from.to_string(),
                to: to.to_string(),
                asset_id: asset_id.to_string(),
                amount,
                witness_id: witness_id.to_string(),
                witness_epoch,
                witness_signer: witness_signer.to_string(),
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("bridge-batch-transfer failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("bridge batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "bridge-batch-pause" | "bridge-batch-resume" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let domain_id = flag_value(flags, "--domain-id").unwrap_or(DEFAULT_BRIDGE_DOMAIN_ID);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let batch = create_bridge_pause_batch(BridgePauseBatchOptions {
                data_dir: PathBuf::from(data_dir),
                domain_id: domain_id.to_string(),
                paused: command == "bridge-batch-pause",
                batch_file: PathBuf::from(batch_file),
            })
            .map_err(|error| format!("{command} failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch)
                .map_err(|error| format!("bridge batch serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "apply-bridge-batch" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let batch_file = flag_value(flags, "--batch-file").ok_or("missing --batch-file")?;
            let certificate_file = flag_value(flags, "--certificate-file").map(PathBuf::from);
            let receipts = apply_bridge_batch(ApplyBatchOptions {
                data_dir: PathBuf::from(data_dir),
                batch_file: PathBuf::from(batch_file),
                certificate_file,
            })
            .map_err(|error| format!("apply-bridge-batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&receipts)
                .map_err(|error| format!("receipt serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "storage-activation-template" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let activation_height = parse_u64_flag(flags, "--activation-height")?;
            let record_file =
                PathBuf::from(flag_value(flags, "--record-file").ok_or("missing --record-file")?);
            let report = create_storage_activation_template(StorageActivationTemplateOptions {
                data_dir,
                activation_height,
                record_file,
            })
            .map_err(|error| format!("storage activation template failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("storage activation template serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-activation-ratify" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let record_file =
                PathBuf::from(flag_value(flags, "--record-file").ok_or("missing --record-file")?);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let amendment_file = PathBuf::from(
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?,
            );
            let amendment = ratify_storage_activation(StorageActivationRatificationOptions {
                data_dir,
                record_file,
                validators,
                support,
                amendment_file,
            })
            .map_err(|error| format!("storage activation authorization failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment).map_err(|error| {
                format!("storage activation authorization serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-activation-batch" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let record_file =
                PathBuf::from(flag_value(flags, "--record-file").ok_or("missing --record-file")?);
            let authorization_amendment_file = PathBuf::from(
                flag_value(flags, "--authorization-amendment-file")
                    .ok_or("missing --authorization-amendment-file")?,
            );
            let batch_file =
                PathBuf::from(flag_value(flags, "--batch-file").ok_or("missing --batch-file")?);
            let batch = create_storage_activation_batch(StorageActivationBatchOptions {
                data_dir,
                record_file,
                authorization_amendment_file,
                batch_file,
            })
            .map_err(|error| format!("storage activation batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("storage activation batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-cancellation-template" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let activation_id = flag_value(flags, "--activation-id")
                .ok_or("missing --activation-id")?
                .to_owned();
            let reason = flag_value(flags, "--reason")
                .ok_or("missing --reason")?
                .to_owned();
            let record_file =
                PathBuf::from(flag_value(flags, "--record-file").ok_or("missing --record-file")?);
            let report = create_storage_cancellation_template(StorageCancellationTemplateOptions {
                data_dir,
                activation_id,
                reason,
                record_file,
            })
            .map_err(|error| format!("storage cancellation template failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("storage cancellation template serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-cancellation-ratify" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let record_file =
                PathBuf::from(flag_value(flags, "--record-file").ok_or("missing --record-file")?);
            let validators =
                split_csv(flag_value(flags, "--validators").ok_or("missing --validators")?);
            let support = split_csv(flag_value(flags, "--support").unwrap_or(""));
            let support = if support.is_empty() {
                validators.clone()
            } else {
                support
            };
            let amendment_file = PathBuf::from(
                flag_value(flags, "--amendment-file").ok_or("missing --amendment-file")?,
            );
            let amendment = ratify_storage_cancellation(StorageCancellationRatificationOptions {
                data_dir,
                record_file,
                validators,
                support,
                amendment_file,
            })
            .map_err(|error| format!("storage cancellation authorization failed: {error}"))?;
            let json = serde_json::to_string_pretty(&amendment).map_err(|error| {
                format!("storage cancellation authorization serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-cancellation-batch" => {
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let record_file =
                PathBuf::from(flag_value(flags, "--record-file").ok_or("missing --record-file")?);
            let authorization_amendment_file = PathBuf::from(
                flag_value(flags, "--authorization-amendment-file")
                    .ok_or("missing --authorization-amendment-file")?,
            );
            let batch_file =
                PathBuf::from(flag_value(flags, "--batch-file").ok_or("missing --batch-file")?);
            let batch = create_storage_cancellation_batch(StorageCancellationBatchOptions {
                data_dir,
                record_file,
                authorization_amendment_file,
                batch_file,
            })
            .map_err(|error| format!("storage cancellation batch failed: {error}"))?;
            let json = serde_json::to_string_pretty(&batch).map_err(|error| {
                format!("storage cancellation batch serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-backend-configure" => {
            if !flag_present(flags, "--offline-confirmed") {
                return Err(
                    "storage-backend-configure requires --offline-confirmed after every process using the data directory has been stopped"
                        .to_string(),
                );
            }
            let mode = flag_value(flags, "--mode")
                .ok_or("missing --mode")?
                .parse::<postfiat_storage::StorageBackendMode>()
                .map_err(|error| error.to_string())?;
            if mode.is_comparison_only() && !flag_present(flags, "--unsafe-comparison-mode") {
                return Err(
                    "legacy-jsonl and bounded-jsonl require --unsafe-comparison-mode and are permitted only on disposable offline qualification clones"
                        .to_string(),
                );
            }
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let report =
                configure_storage_backend(StorageBackendConfigureOptions { data_dir, mode })
                    .map_err(|error| format!("storage backend configure failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("storage backend report serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "ordered-history-index-rebuild" => {
            if !flag_present(flags, "--offline-confirmed") {
                return Err(
                    "ordered-history-index-rebuild requires --offline-confirmed after every process using the data directory has been stopped"
                        .to_string(),
                );
            }
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let store = NodeStore::try_new(&data_dir)
                .map_err(|error| format!("ordered-history index open failed: {error}"))?;
            let report = store
                .rebuild_ordered_history_index()
                .map_err(|error| format!("ordered-history index rebuild failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("ordered-history index report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-rebuild-transactional" => {
            if !flag_present(flags, "--offline-confirmed") {
                return Err(
                    "storage-rebuild-transactional requires --offline-confirmed after every process using the data directory has been stopped"
                        .to_string(),
                );
            }
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let output_dir =
                PathBuf::from(flag_value(flags, "--output-dir").ok_or("missing --output-dir")?);
            let expected_tip = flag_value(flags, "--expected-tip")
                .ok_or("missing --expected-tip")?
                .to_string();
            let expected_state_root = flag_value(flags, "--expected-state-root")
                .ok_or("missing --expected-state-root")?
                .to_string();
            let report = rebuild_transactional_storage(StorageMigrationOptions {
                data_dir,
                output_dir,
                expected_tip,
                expected_state_root,
                verify_only: flag_present(flags, "--verify-only"),
            })
            .map_err(|error| format!("storage transactional rebuild failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("storage migration report serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "storage-integrity-migrate-legacy" => {
            if !flag_present(flags, "--offline-confirmed") {
                return Err(
                    "storage-integrity-migrate-legacy requires --offline-confirmed after every process using the data directory has been stopped"
                        .to_string(),
                );
            }
            let data_dir =
                PathBuf::from(flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR));
            let store = NodeStore::try_new_for_legacy_migration(&data_dir)
                .map_err(|error| format!("storage integrity migration open failed: {error}"))?;
            store
                .migrate_legacy_state()
                .map_err(|error| format!("storage integrity migration failed: {error}"))?;
            let report = status(NodeOptions { data_dir })
                .map_err(|error| format!("post-migration status verification failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report)
                .map_err(|error| format!("status serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "deployment-publisher-key-create" => {
            let publisher_key_file =
                flag_value(flags, "--publisher-key-file").ok_or("missing --publisher-key-file")?;
            let public =
                create_deployment_publisher_private_key(DeploymentPublisherKeyCreateOptions {
                    publisher_key_file: PathBuf::from(publisher_key_file),
                })
                .map_err(|error| format!("deployment-publisher-key-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&public).map_err(|error| {
                format!("deployment publisher key serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "deployment-publisher-key-export" => {
            let publisher_key_file =
                flag_value(flags, "--publisher-key-file").ok_or("missing --publisher-key-file")?;
            let public_key_file =
                flag_value(flags, "--public-key-file").ok_or("missing --public-key-file")?;
            let public =
                export_deployment_publisher_public_key(DeploymentPublisherKeyExportOptions {
                    publisher_key_file: PathBuf::from(publisher_key_file),
                    public_key_file: PathBuf::from(public_key_file),
                })
                .map_err(|error| format!("deployment-publisher-key-export failed: {error}"))?;
            let json = serde_json::to_string_pretty(&public).map_err(|error| {
                format!("deployment publisher key serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "deployment-validator-units-stage" => {
            let required = |name: &str| {
                flag_value(flags, name)
                    .map(str::to_string)
                    .ok_or_else(|| format!("missing {name}"))
            };
            let report = stage_deployment_validator_units(DeploymentValidatorUnitsStageOptions {
                release_id: required("--release-id")?,
                topology_file: PathBuf::from(required("--topology-file")?),
                binary_file: PathBuf::from(required("--binary-file")?),
                swap_circuit_metadata_file: PathBuf::from(required(
                    "--swap-circuit-metadata-file",
                )?),
                private_egress_circuit_metadata_file: PathBuf::from(required(
                    "--private-egress-circuit-metadata-file",
                )?),
                output_dir: PathBuf::from(required("--output-dir")?),
                signer_shape: match flag_value(flags, "--signer-shape") {
                    None | Some("two-user") => DeploymentSignerShape::TwoUser,
                    Some("key-file") => {
                        eprintln!(
                            "deployment-validator-units-stage: --signer-shape key-file keeps the validator key in the data directory; use it for local test networks only"
                        );
                        DeploymentSignerShape::KeyFile
                    }
                    Some(other) => {
                        return Err(format!(
                            "--signer-shape must be key-file or two-user, not `{other}`"
                        ))
                    }
                },
                key_file_validators: flag_value(flags, "--key-file-validators")
                    .map(|list| {
                        list.split(',')
                            .map(str::trim)
                            .filter(|id| !id.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            })
            .map_err(|error| format!("deployment-validator-units-stage failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("deployment validator stage serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "deployment-manifest-create" => {
            let required = |name: &str| {
                flag_value(flags, name)
                    .map(str::to_string)
                    .ok_or_else(|| format!("missing {name}"))
            };
            let valid_from_unix = required("--valid-from-unix")?
                .parse::<u64>()
                .map_err(|_| "--valid-from-unix must be a u64".to_string())?;
            let valid_until_unix = required("--valid-until-unix")?
                .parse::<u64>()
                .map_err(|_| "--valid-until-unix must be a u64".to_string())?;
            let protocol_version = required("--protocol-version")?
                .parse::<u32>()
                .map_err(|_| "--protocol-version must be a u32".to_string())?;
            let manifest = create_deployment_manifest(DeploymentManifestCreateOptions {
                deployment_id: required("--deployment-id")?,
                valid_from_unix,
                valid_until_unix,
                chain_id: required("--chain-id")?,
                genesis_hash: required("--genesis-hash")?,
                git_revision: required("--git-revision")?,
                binary_file: PathBuf::from(required("--binary-file")?),
                build_profile: required("--build-profile")?,
                build_features: required("--build-features")?
                    .split(',')
                    .map(str::to_string)
                    .collect(),
                protocol_version,
                rpc_schema: required("--rpc-schema")?,
                service_unit_file: PathBuf::from(required("--service-unit-file")?),
                environment_file: PathBuf::from(required("--environment-file")?),
                validator_bindings_file: PathBuf::from(required("--validator-bindings-file")?),
                topology_file: PathBuf::from(required("--topology-file")?),
                swap_circuit_metadata_file: PathBuf::from(required(
                    "--swap-circuit-metadata-file",
                )?),
                private_egress_circuit_metadata_file: PathBuf::from(required(
                    "--private-egress-circuit-metadata-file",
                )?),
                publisher_key_file: PathBuf::from(required("--publisher-key-file")?),
                manifest_file: PathBuf::from(required("--manifest-file")?),
            })
            .map_err(|error| format!("deployment-manifest-create failed: {error}"))?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("deployment manifest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "deployment-manifest-verify" => {
            let manifest_file =
                flag_value(flags, "--manifest-file").ok_or("missing --manifest-file")?;
            let trusted_publisher_key_file = flag_value(flags, "--trusted-publisher-key-file")
                .ok_or("missing --trusted-publisher-key-file")?;
            let now_unix = flag_value(flags, "--now-unix")
                .map(|value| {
                    value
                        .parse::<u64>()
                        .map_err(|_| "--now-unix must be a u64".to_string())
                })
                .transpose()?;
            let validator_id = flag_value(flags, "--validator-id").map(str::to_string);
            let validator_bindings_file =
                flag_value(flags, "--validator-bindings-file").map(PathBuf::from);
            let runtime_binary_file = flag_value(flags, "--runtime-binary-file").map(PathBuf::from);
            let runtime_topology_file =
                flag_value(flags, "--runtime-topology-file").map(PathBuf::from);
            let runtime_swap_circuit_metadata_file =
                flag_value(flags, "--runtime-swap-circuit-metadata-file").map(PathBuf::from);
            let runtime_private_egress_circuit_metadata_file =
                flag_value(flags, "--runtime-private-egress-circuit-metadata-file")
                    .map(PathBuf::from);
            let verified_record_file = std::env::var_os("POSTFIAT_DEPLOYMENT_VERIFIED_RECORD")
                .filter(|path| !path.is_empty())
                .map(PathBuf::from);
            let manifest = verify_deployment_manifest_with_record(
                DeploymentManifestVerifyOptions {
                    manifest_file: PathBuf::from(manifest_file),
                    trusted_publisher_key_file: PathBuf::from(trusted_publisher_key_file),
                    now_unix,
                    validator_id,
                    validator_bindings_file,
                    runtime_binary_file,
                    runtime_topology_file,
                    runtime_swap_circuit_metadata_file,
                    runtime_private_egress_circuit_metadata_file,
                },
                verified_record_file.as_deref(),
            )
            .map_err(|error| format!("deployment-manifest-verify failed: {error}"))?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("deployment manifest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "snapshot-publisher-key-export" => {
            let publisher_key_file =
                flag_value(flags, "--publisher-key-file").ok_or("missing --publisher-key-file")?;
            let public_key_file =
                flag_value(flags, "--public-key-file").ok_or("missing --public-key-file")?;
            let public = export_snapshot_publisher_public_key(SnapshotPublisherKeyExportOptions {
                publisher_key_file: PathBuf::from(publisher_key_file),
                public_key_file: PathBuf::from(public_key_file),
            })
            .map_err(|error| format!("snapshot-publisher-key-export failed: {error}"))?;
            let json = serde_json::to_string_pretty(&public)
                .map_err(|error| format!("snapshot publisher key serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "snapshot-export-signed" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let publisher_key_file =
                flag_value(flags, "--publisher-key-file").ok_or("missing --publisher-key-file")?;
            let manifest = export_signed_snapshot(SignedSnapshotExportOptions {
                data_dir: PathBuf::from(data_dir),
                snapshot_dir: PathBuf::from(snapshot_dir),
                publisher_key_file: PathBuf::from(publisher_key_file),
            })
            .map_err(|error| format!("snapshot-export-signed failed: {error}"))?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("signed snapshot serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "snapshot-export-signed-finalized-checkpoint" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let publisher_key_file =
                flag_value(flags, "--publisher-key-file").ok_or("missing --publisher-key-file")?;
            let manifest =
                export_signed_snapshot_from_finalized_checkpoint(SignedSnapshotExportOptions {
                    data_dir: PathBuf::from(data_dir),
                    snapshot_dir: PathBuf::from(snapshot_dir),
                    publisher_key_file: PathBuf::from(publisher_key_file),
                })
                .map_err(|error| {
                    format!("snapshot-export-signed-finalized-checkpoint failed: {error}")
                })?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("signed snapshot serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "snapshot-import-signed" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let trusted_publisher_key_file = flag_value(flags, "--trusted-publisher-key-file")
                .ok_or("missing --trusted-publisher-key-file")?;
            let node_id = flag_value(flags, "--node-id").map(str::to_string);
            let report = import_signed_snapshot(SignedSnapshotImportOptions {
                data_dir: PathBuf::from(data_dir),
                snapshot_dir: PathBuf::from(snapshot_dir),
                trusted_publisher_key_file: PathBuf::from(trusted_publisher_key_file),
                node_id,
            })
            .map_err(|error| format!("snapshot-import-signed failed: {error}"))?;
            let json = report.to_json().map_err(|error| {
                format!("signed snapshot import report serialization failed: {error}")
            })?;
            print!("{json}");
            Ok(())
        }
        "snapshot-import-signed-finalized-checkpoint" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let trusted_publisher_key_file = flag_value(flags, "--trusted-publisher-key-file")
                .ok_or("missing --trusted-publisher-key-file")?;
            let node_id = flag_value(flags, "--node-id").map(str::to_string);
            let report =
                import_signed_snapshot_from_finalized_checkpoint(SignedSnapshotImportOptions {
                    data_dir: PathBuf::from(data_dir),
                    snapshot_dir: PathBuf::from(snapshot_dir),
                    trusted_publisher_key_file: PathBuf::from(trusted_publisher_key_file),
                    node_id,
                })
                .map_err(|error| {
                    format!("snapshot-import-signed-finalized-checkpoint failed: {error}")
                })?;
            let json = report.to_json().map_err(|error| {
                format!("signed snapshot import report serialization failed: {error}")
            })?;
            print!("{json}");
            Ok(())
        }
        #[cfg(feature = "keyed-ledger")]
        "engine-checkpoint-export" | "engine-checkpoint-import" => {
            let path = |flag| {
                flag_value(flags, flag)
                    .map(Path::new)
                    .ok_or_else(|| format!("missing {flag}"))
            };
            let data = path("--data-dir")?;
            let snapshot = path("--snapshot-dir")?;
            let cut = if command == "engine-checkpoint-export" {
                postfiat_node::keyed_ledger::export_checkpoint(data, snapshot)
            } else {
                postfiat_node::keyed_ledger::import_checkpoint(
                    data,
                    snapshot,
                    flag_value(flags, "--node-id").ok_or("missing --node-id")?,
                    path("--genesis-file")?,
                    path("--faucet-account-file")?,
                    path("--genesis-registry-file")?,
                    flag_value(flags, "--expected-state-root")
                        .ok_or("missing --expected-state-root")?,
                )
            }
            .map_err(|error| format!("{command} failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string(&cut).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        "snapshot-export" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let manifest = export_snapshot(SnapshotExportOptions {
                data_dir: PathBuf::from(data_dir),
                snapshot_dir: PathBuf::from(snapshot_dir),
            })
            .map_err(|error| format!("snapshot-export failed: {error}"))?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("snapshot manifest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "snapshot-export-finalized-checkpoint" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let manifest = export_snapshot_from_finalized_checkpoint(SnapshotExportOptions {
                data_dir: PathBuf::from(data_dir),
                snapshot_dir: PathBuf::from(snapshot_dir),
            })
            .map_err(|error| format!("snapshot-export-finalized-checkpoint failed: {error}"))?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("snapshot manifest serialization failed: {error}"))?;
            println!("{json}");
            Ok(())
        }
        "snapshot-import" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let node_id = flag_value(flags, "--node-id").map(str::to_string);
            let report = import_snapshot(SnapshotImportOptions {
                data_dir: PathBuf::from(data_dir),
                snapshot_dir: PathBuf::from(snapshot_dir),
                node_id,
            })
            .map_err(|error| format!("snapshot-import failed: {error}"))?;
            let json = report
                .to_json()
                .map_err(|error| format!("snapshot import report serialization failed: {error}"))?;
            print!("{json}");
            Ok(())
        }
        "snapshot-import-finalized-checkpoint" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let snapshot_dir =
                flag_value(flags, "--snapshot-dir").ok_or("missing --snapshot-dir")?;
            let node_id = flag_value(flags, "--node-id").map(str::to_string);
            let report = import_snapshot_from_finalized_checkpoint(SnapshotImportOptions {
                data_dir: PathBuf::from(data_dir),
                snapshot_dir: PathBuf::from(snapshot_dir),
                node_id,
            })
            .map_err(|error| format!("snapshot-import-finalized-checkpoint failed: {error}"))?;
            let json = report.to_json().map_err(|error| {
                format!("finalized checkpoint snapshot import report serialization failed: {error}")
            })?;
            print!("{json}");
            Ok(())
        }
        "verify-finalized-checkpoint" => {
            let data_dir = flag_value(flags, "--data-dir").unwrap_or(DEFAULT_DATA_DIR);
            let report = verify_finalized_checkpoint(NodeOptions {
                data_dir: PathBuf::from(data_dir),
            })
            .map_err(|error| format!("verify-finalized-checkpoint failed: {error}"))?;
            let json = serde_json::to_string_pretty(&report).map_err(|error| {
                format!("checkpoint verification serialization failed: {error}")
            })?;
            println!("{json}");
            Ok(())
        }
        "release-manifest-verify" => {
            // Pre-start check of a packaged unit: the manifest is signed by the
            // pinned 2-of-3 keyset and names the binary about to run.
            use postfiat_node::release_upgrade::{
                host_release_architecture, verify_installed_release, DEFAULT_RELEASE_KEYSET_FILE,
            };
            let manifest_file =
                flag_value(flags, "--manifest-file").ok_or("missing --manifest-file")?;
            let keyset_file =
                flag_value(flags, "--keyset-file").unwrap_or(DEFAULT_RELEASE_KEYSET_FILE);
            let runtime_binary = match flag_value(flags, "--runtime-binary-file") {
                Some(path) => PathBuf::from(path),
                None => env::current_exe()
                    .map_err(|error| format!("cannot find the running binary: {error}"))?,
            };
            let architecture = match flag_value(flags, "--arch") {
                Some(arch) => arch.to_string(),
                None => host_release_architecture()?.to_string(),
            };
            let verification = verify_installed_release(
                Path::new(manifest_file),
                Path::new(keyset_file),
                &runtime_binary,
                &architecture,
            )
            .map_err(|error| format!("release-manifest-verify failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string_pretty(&verification)
                    .map_err(|error| format!("serialization failed: {error}"))?
            );
            Ok(())
        }
        "release-key-create" => {
            // One of the three offline release keys. The private half is written
            // owner-only and never printed.
            let signer_id = flag_value(flags, "--signer-id").ok_or("missing --signer-id")?;
            let role = flag_value(flags, "--role").ok_or("missing --role")?;
            let out_file =
                PathBuf::from(flag_value(flags, "--out-file").ok_or("missing --out-file")?);
            if out_file.exists() {
                return Err(format!(
                    "`{}` already exists; a key is never overwritten",
                    out_file.display()
                ));
            }
            let keypair = postfiat_crypto_provider::ml_dsa_65_keygen()
                .map_err(|error| format!("release-key-create failed: {error}"))?;
            let public_key_hex = postfiat_crypto_provider::bytes_to_hex(&keypair.public_key);
            let publisher = postfiat_crypto_provider::address_from_public_key(&keypair.public_key);
            let private = serde_json::json!({
                "schema": "postfiat.release_signer_key.v1",
                "signer_id": signer_id,
                "role": role,
                "publisher": publisher,
                "algorithm_id": postfiat_crypto_provider::ML_DSA_65_ALGORITHM,
                "public_key_hex": public_key_hex,
                "private_key_hex": postfiat_crypto_provider::bytes_to_hex(&keypair.private_key),
            });
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut file = std::fs::OpenOptions::new()
                    .create_new(true)
                    .write(true)
                    .mode(0o600)
                    .open(&out_file)
                    .map_err(|error| format!("write `{}` failed: {error}", out_file.display()))?;
                file.write_all(private.to_string().as_bytes())
                    .and_then(|()| file.sync_all())
                    .map_err(|error| format!("write `{}` failed: {error}", out_file.display()))?;
            }
            // The public entry for the keyset file.
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "signer_id": signer_id,
                    "role": role,
                    "publisher": publisher,
                    "public_key_hex": public_key_hex,
                }))
                .map_err(|error| format!("serialization failed: {error}"))?
            );
            Ok(())
        }
        "release-build-info" => {
            // What this binary is: the facts a release manifest states about it.
            let binary = env::current_exe()
                .map_err(|error| format!("cannot find the running binary: {error}"))?;
            let (sha256, size_bytes) =
                postfiat_node::release_upgrade::sha256_file_and_size(&binary)
                    .map_err(|error| format!("read `{}` failed: {error}", binary.display()))?;
            println!(
                "{}",
                serde_json::json!({
                    "schema": "postfiat-node-release-build-info-v1",
                    "architecture": postfiat_node::release_upgrade::host_release_architecture()?,
                    "build_git_revision": env!("POSTFIAT_BUILD_GIT_REV"),
                    "build_profile": env!("POSTFIAT_BUILD_PROFILE"),
                    "new_devnet_accounts": cfg!(feature = "new-devnet-accounts"),
                    "binary_sha256": sha256,
                    "binary_size_bytes": size_bytes,
                })
            );
            Ok(())
        }
        "release-manifest-create" => {
            // Builds the unsigned manifest of a release from its artifacts.
            use postfiat_node::release_upgrade::{
                create_release_manifest_v3, ReleaseCheckpointV3, ReleaseKeysetV1,
                ReleaseManifestInputs, ReleaseRolloutV3,
            };
            let need =
                |flag: &str| flag_value(flags, flag).ok_or_else(|| format!("missing {flag}"));
            let number = |flag: &str| -> Result<u64, String> {
                need(flag)?
                    .parse::<u64>()
                    .map_err(|_| format!("{flag} must be a number"))
            };
            let keyset: ReleaseKeysetV1 = serde_json::from_slice(
                &fs::read(need("--keyset-file")?)
                    .map_err(|error| format!("read --keyset-file failed: {error}"))?,
            )
            .map_err(|error| format!("invalid release keyset: {error}"))?;
            let rollout = match flag_value(flags, "--activation-height") {
                None => ReleaseRolloutV3 {
                    mode: "rolling".to_string(),
                    activation_height: None,
                    advance_warning_blocks: None,
                    halt_if_missed: false,
                },
                Some(_) => ReleaseRolloutV3 {
                    mode: "activation_height".to_string(),
                    activation_height: Some(number("--activation-height")?),
                    advance_warning_blocks: Some(number("--advance-warning-blocks")?),
                    halt_if_missed: true,
                },
            };
            let inputs = ReleaseManifestInputs {
                release_id: need("--release-id")?.to_string(),
                release_sequence: number("--release-sequence")?,
                created_unix: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs()),
                valid_days: flag_value(flags, "--valid-days")
                    .unwrap_or("90")
                    .parse::<u64>()
                    .map_err(|_| "--valid-days must be a number".to_string())?,
                chain_id: need("--chain-id")?.to_string(),
                genesis_hash: need("--genesis-hash")?.to_string(),
                git_revision: need("--git-revision")?.to_string(),
                build_features: need("--build-features")?
                    .split(',')
                    .map(str::trim)
                    .filter(|feature| !feature.is_empty())
                    .map(str::to_string)
                    .collect(),
                protocol_version: number("--protocol-version")? as u32,
                min_compatible_protocol_version: number("--min-compatible-protocol-version")?
                    as u32,
                rollout,
                checkpoint: ReleaseCheckpointV3 {
                    height: number("--checkpoint-height")?,
                    block_hash: need("--checkpoint-block-hash")?.to_string(),
                    state_root: need("--checkpoint-state-root")?.to_string(),
                    certificate_id: need("--checkpoint-certificate-id")?.to_string(),
                    committee_epoch: number("--checkpoint-committee-epoch")?,
                },
                url_base: need("--url-base")?.to_string(),
                binary_x86_64: PathBuf::from(need("--binary-x86-64")?),
                binary_aarch64: PathBuf::from(need("--binary-aarch64")?),
                systemd_bundle: PathBuf::from(need("--systemd-bundle")?),
                docker_profiles: PathBuf::from(need("--docker-profiles")?),
                sbom: PathBuf::from(need("--sbom")?),
                checksums: PathBuf::from(need("--checksums")?),
                swap_circuit_metadata: PathBuf::from(need("--swap-circuit-metadata")?),
                private_egress_circuit_metadata: PathBuf::from(need(
                    "--private-egress-circuit-metadata",
                )?),
            };
            let output = PathBuf::from(need("--output")?);
            if output.exists() {
                return Err(format!(
                    "`{}` already exists; a manifest is never overwritten",
                    output.display()
                ));
            }
            let manifest = create_release_manifest_v3(&inputs, &keyset)?;
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("serialization failed: {error}"))?;
            fs::write(&output, format!("{json}\n"))
                .map_err(|error| format!("write `{}` failed: {error}", output.display()))?;
            println!(
                "unsigned manifest of `{}` (sequence {}) written to {}",
                manifest.release_id,
                manifest.release_sequence,
                output.display()
            );
            Ok(())
        }
        "release-manifest-sign" => {
            // Adds this signer's signature to a manifest. Run once per signer,
            // each on its own machine; two signatures make a release.
            use postfiat_node::release_upgrade::{sign_release_manifest_v3, ReleaseManifestV3};
            let manifest_file = PathBuf::from(
                flag_value(flags, "--manifest-file").ok_or("missing --manifest-file")?,
            );
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let key: serde_json::Value = serde_json::from_slice(
                &fs::read(key_file)
                    .map_err(|error| format!("read `{key_file}` failed: {error}"))?,
            )
            .map_err(|error| format!("invalid release signer key file: {error}"))?;
            let field = |name: &str| -> Result<String, String> {
                key[name]
                    .as_str()
                    .map(str::to_string)
                    .ok_or_else(|| format!("release signer key file has no `{name}`"))
            };
            let mut manifest: ReleaseManifestV3 =
                serde_json::from_slice(&fs::read(&manifest_file).map_err(|error| {
                    format!("read `{}` failed: {error}", manifest_file.display())
                })?)
                .map_err(|error| format!("invalid release manifest: {error}"))?;
            let signer_id = field("signer_id")?;
            if manifest.signatures.iter().any(|s| s.signer_id == signer_id) {
                return Err(format!(
                    "the manifest already carries a signature of `{signer_id}`"
                ));
            }
            let signature = sign_release_manifest_v3(
                &manifest,
                &signer_id,
                &field("publisher")?,
                &field("public_key_hex")?,
                &field("private_key_hex")?,
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs()),
            )?;
            manifest.signatures.push(signature);
            let json = serde_json::to_string_pretty(&manifest)
                .map_err(|error| format!("serialization failed: {error}"))?;
            fs::write(&manifest_file, format!("{json}\n"))
                .map_err(|error| format!("write `{}` failed: {error}", manifest_file.display()))?;
            println!(
                "signed by `{signer_id}`: {} signature(s)",
                manifest.signatures.len()
            );
            Ok(())
        }
        "release-keyset-rotation-sign" => {
            // Adds this signer's signature to a keyset rotation. The file is
            // created from --new-keyset-file and --prior-keyset-id when absent.
            use postfiat_node::release_upgrade::{
                sign_release_keyset_rotation, ReleaseKeysetRotationV1, ReleaseKeysetV1,
                RELEASE_KEYSET_ROTATION_SCHEMA,
            };
            let rotation_file = PathBuf::from(
                flag_value(flags, "--rotation-file").ok_or("missing --rotation-file")?,
            );
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let key: serde_json::Value = serde_json::from_slice(
                &fs::read(key_file)
                    .map_err(|error| format!("read `{key_file}` failed: {error}"))?,
            )
            .map_err(|error| format!("invalid release signer key file: {error}"))?;
            let signer_id = key["signer_id"]
                .as_str()
                .ok_or("release signer key file has no `signer_id`")?;
            let private_key_hex = key["private_key_hex"]
                .as_str()
                .ok_or("release signer key file has no `private_key_hex`")?;
            let mut rotation: ReleaseKeysetRotationV1 = if rotation_file.exists() {
                serde_json::from_slice(&fs::read(&rotation_file).map_err(|error| {
                    format!("read `{}` failed: {error}", rotation_file.display())
                })?)
                .map_err(|error| format!("invalid keyset rotation: {error}"))?
            } else {
                let new_keyset_file =
                    flag_value(flags, "--new-keyset-file").ok_or("missing --new-keyset-file")?;
                let new_keyset: ReleaseKeysetV1 = serde_json::from_slice(
                    &fs::read(new_keyset_file)
                        .map_err(|error| format!("read `{new_keyset_file}` failed: {error}"))?,
                )
                .map_err(|error| format!("invalid new keyset: {error}"))?;
                ReleaseKeysetRotationV1 {
                    schema: RELEASE_KEYSET_ROTATION_SCHEMA.to_string(),
                    prior_keyset_id: flag_value(flags, "--prior-keyset-id")
                        .ok_or("missing --prior-keyset-id")?
                        .to_string(),
                    new_keyset,
                    signatures: Vec::new(),
                }
            };
            if rotation.signatures.iter().any(|s| s.signer_id == signer_id) {
                return Err(format!(
                    "the rotation already carries a signature of `{signer_id}`"
                ));
            }
            rotation.signatures.push(sign_release_keyset_rotation(
                &rotation.new_keyset,
                signer_id,
                private_key_hex,
            )?);
            let json = serde_json::to_string_pretty(&rotation)
                .map_err(|error| format!("serialization failed: {error}"))?;
            fs::write(&rotation_file, format!("{json}\n"))
                .map_err(|error| format!("write `{}` failed: {error}", rotation_file.display()))?;
            println!(
                "signed by `{signer_id}`: {} signature(s)",
                rotation.signatures.len()
            );
            Ok(())
        }
        "tasknode-bind" => {
            // Signs the one-time challenge that binds this validator to a Task
            // Node account. The challenge is read from stdin, exactly as Task
            // Node issued it. It opens no network connection: getting the
            // challenge and handing in the proof is the caller's part.
            unsafe {
                // No core dump of a process that may hold a key.
                let limit = libc::rlimit {
                    rlim_cur: 0,
                    rlim_max: 0,
                };
                libc::setrlimit(libc::RLIMIT_CORE, &limit);
                libc::prctl(libc::PR_SET_DUMPABLE, 0);
            }
            let validator_id =
                flag_value(flags, "--validator-id").ok_or("missing --validator-id")?;
            let mut challenge = String::new();
            std::io::Read::read_to_string(
                &mut std::io::Read::take(std::io::stdin(), 514),
                &mut challenge,
            )
            .map_err(|_| "the challenge on stdin is not UTF-8".to_string())?;
            // One trailing newline is what a shell adds; nothing else is changed.
            let challenge = challenge.strip_suffix('\n').unwrap_or(&challenge);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |elapsed| elapsed.as_secs());
            let proof = match (
                flag_value(flags, "--signer-socket"),
                flag_value(flags, "--key-file"),
            ) {
                (Some(socket), None) => {
                    postfiat_node::validate_tasknode_challenge(challenge, now)
                        .map_err(|reason| format!("tasknode-bind refused: {reason}"))?;
                    postfiat_node::tasknode_binding_proof_via_socket(
                        Path::new(socket),
                        Duration::from_secs(10),
                        validator_id,
                        challenge,
                    )
                }
                (None, Some(key_file)) => postfiat_node::tasknode_binding_proof_from_key_file(
                    Path::new(key_file),
                    validator_id,
                    challenge,
                    now,
                ),
                _ => {
                    return Err(
                        "tasknode-bind needs exactly one of --signer-socket and --key-file"
                            .to_string(),
                    )
                }
            }
            .map_err(|error| format!("tasknode-bind failed: {error}"))?;
            println!(
                "{}",
                serde_json::to_string(&proof)
                    .map_err(|error| format!("proof serialization failed: {error}"))?
            );
            Ok(())
        }
        "rpc-http-edge" => {
            use postfiat_node::rpc_http_edge::{run_rpc_http_edge, RpcHttpEdgeOptions};
            let parse_port = |flag: &str, default: u16| -> Result<u16, String> {
                match flag_value(flags, flag) {
                    Some(raw) => raw
                        .parse::<u16>()
                        .map_err(|_| format!("{flag} must be a u16")),
                    None => Ok(default),
                }
            };
            let validator_profile = match flag_value(flags, "--genesis-file") {
                Some(path) => {
                    let genesis: postfiat_types::Genesis = serde_json::from_reader(
                        std::fs::File::open(path).map_err(|e| e.to_string())?,
                    )
                    .map_err(|e| e.to_string())?;
                    genesis.validate()?;
                    genesis.validator_profile.is_some()
                }
                None => false,
            };
            let options = RpcHttpEdgeOptions {
                validator_profile,
                listen_host: flag_value(flags, "--listen-host")
                    .unwrap_or("127.0.0.1")
                    .to_string(),
                listen_port: parse_port("--listen-port", 8650)?,
                upstream_host: flag_value(flags, "--upstream-host")
                    .unwrap_or("127.0.0.1")
                    .to_string(),
                upstream_port: parse_port("--upstream-port", 27651)?,
                allow_private_action_admission: flag_present(
                    flags,
                    "--allow-private-action-admission",
                ),
                max_connections: flag_value(flags, "--max-connections")
                    .unwrap_or("64")
                    .parse::<usize>()
                    .map_err(|_| "--max-connections must be a usize".to_string())?,
                timeout_ms: flag_value(flags, "--timeout-ms")
                    .unwrap_or("15000")
                    .parse::<u64>()
                    .map_err(|_| "--timeout-ms must be a u64".to_string())?,
                rate_per_second: flag_value(flags, "--rate-per-second")
                    .unwrap_or("20")
                    .parse::<u32>()
                    .map_err(|_| "--rate-per-second must be a u32".to_string())?,
                burst: flag_value(flags, "--burst")
                    .unwrap_or("40")
                    .parse::<u32>()
                    .map_err(|_| "--burst must be a u32".to_string())?,
                max_requests: None,
            };
            run_rpc_http_edge(options)
        }
        "top" => {
            // Help first: before any connection is made.
            if help_requested(flags, TOP_VALUE_FLAGS) {
                print!("{TOP_USAGE}");
                return Ok(());
            }
            use postfiat_node::validator_top::{
                run_validator_top, ValidatorTopOptions, DEFAULT_OBSERVER_KEYSET_FILE,
                DEFAULT_TOP_REFRESH_MS, DEFAULT_TOP_RELEASE_KEYSET_FILE, DEFAULT_TOP_RPC_HOST,
                DEFAULT_TOP_RPC_PORT,
            };
            let rpc_host = flag_value(flags, "--rpc-host")
                .unwrap_or(DEFAULT_TOP_RPC_HOST)
                .to_string();
            let rpc_port = match flag_value(flags, "--rpc-port") {
                Some(raw) => raw
                    .parse::<u16>()
                    .map_err(|_| "--rpc-port must be a u16".to_string())?,
                None => DEFAULT_TOP_RPC_PORT,
            };
            let refresh_ms = match flag_value(flags, "--refresh-ms") {
                Some(raw) => raw
                    .parse::<u64>()
                    .map_err(|_| "--refresh-ms must be a u64".to_string())?,
                None => DEFAULT_TOP_REFRESH_MS,
            };
            let rpc_timeout_ms = match flag_value(flags, "--timeout-ms") {
                Some(raw) => raw
                    .parse::<u64>()
                    .map_err(|_| "--timeout-ms must be a u64".to_string())?,
                None => 5_000,
            };
            let now_unix = flag_value(flags, "--now-unix")
                .map(|raw| {
                    raw.parse::<u64>()
                        .map_err(|_| "--now-unix must be a u64".to_string())
                })
                .transpose()?;
            let options = ValidatorTopOptions {
                rpc_host,
                rpc_port,
                allow_remote_rpc: flag_present(flags, "--allow-remote-rpc"),
                data_dir: flag_value(flags, "--data-dir").map(PathBuf::from),
                uptime_feed_url: flag_value(flags, "--uptime-feed-url").map(str::to_string),
                uptime_feed_file: flag_value(flags, "--uptime-feed-file").map(PathBuf::from),
                observer_keyset_file: PathBuf::from(
                    flag_value(flags, "--observer-keyset-file")
                        .unwrap_or(DEFAULT_OBSERVER_KEYSET_FILE),
                ),
                release_manifest_url: flag_value(flags, "--release-manifest-url")
                    .map(str::to_string),
                release_manifest_file: flag_value(flags, "--release-manifest-file")
                    .map(PathBuf::from),
                release_keyset_file: PathBuf::from(
                    flag_value(flags, "--release-keyset-file")
                        .unwrap_or(DEFAULT_TOP_RELEASE_KEYSET_FILE),
                ),
                refresh_ms,
                once: flag_present(flags, "--once"),
                json: flag_present(flags, "--json"),
                no_color: flag_present(flags, "--no-color"),
                rpc_timeout_ms,
                now_unix,
            };
            run_validator_top(&options)
        }
        "observer-key-create" => {
            let key_file =
                PathBuf::from(flag_value(flags, "--key-file").ok_or("missing --key-file")?);
            let observer_id = flag_value(flags, "--observer-id").ok_or("missing --observer-id")?;
            let region = flag_value(flags, "--region").ok_or("missing --region")?;
            let operator_group =
                flag_value(flags, "--operator-group").ok_or("missing --operator-group")?;
            let created = postfiat_node::validator_uptime::create_observer_key_file(
                &key_file,
                observer_id,
                region,
                operator_group,
            )
            .map_err(|error| format!("observer-key-create failed: {error}"))?;
            let summary = serde_json::json!({
                "schema": "postfiat.observer_public_key.v1",
                "observer_id": created.observer_id,
                "region": created.region,
                "operator_group": created.operator_group,
                "address": created.address,
                "algorithm_id": created.algorithm_id,
                "public_key_hex": created.public_key_hex,
                "key_file": key_file.display().to_string(),
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&summary)
                    .map_err(|error| format!("observer key serialize failed: {error}"))?
            );
            Ok(())
        }
        "observer-uptime-sign" => {
            // Signs one observer's attestation. The input names the facts per
            // validator; every derived field is computed here, so an observer
            // cannot sign a row that does not follow from its facts.
            use postfiat_node::validator_uptime::{
                sign_observer_attestation, ObserverPrivateKeyFileV1, UnsignedObserverAttestationV1,
            };
            let key_file = flag_value(flags, "--key-file").ok_or("missing --key-file")?;
            let input_file = flag_value(flags, "--input-file").ok_or("missing --input-file")?;
            let key: ObserverPrivateKeyFileV1 = serde_json::from_slice(
                &fs::read(key_file).map_err(|error| format!("read --key-file failed: {error}"))?,
            )
            .map_err(|error| format!("parse --key-file failed: {error}"))?;
            let unsigned: UnsignedObserverAttestationV1 = serde_json::from_slice(
                &fs::read(input_file)
                    .map_err(|error| format!("read --input-file failed: {error}"))?,
            )
            .map_err(|error| format!("parse --input-file failed: {error}"))?;
            let attestation = sign_observer_attestation(&key, &unsigned)?;
            let json = serde_json::to_string_pretty(&attestation)
                .map_err(|error| format!("attestation serialize failed: {error}"))?;
            if let Some(path) = flag_value(flags, "--output-file") {
                fs::write(path, format!("{json}\n"))
                    .map_err(|error| format!("write --output-file failed: {error}"))?;
            } else {
                println!("{json}");
            }
            Ok(())
        }
        "observer-uptime-bundle" => {
            // Bundles the observers' attestation files into one feed. Needs no key.
            use postfiat_node::validator_uptime::{
                bundle_validator_uptime_feed, parse_observer_keyset, ObserverAttestationEnvelopeV1,
                ObserverKeysetV1,
            };
            let keyset_file = flag_value(flags, "--keyset-file").ok_or("missing --keyset-file")?;
            let output_file = flag_value(flags, "--output-file").ok_or("missing --output-file")?;
            let now_unix = match flag_value(flags, "--now-unix") {
                Some(raw) => raw
                    .parse::<i64>()
                    .map_err(|_| "--now-unix must be an integer".to_string())?,
                None => std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs() as i64),
            };
            let keyset: ObserverKeysetV1 = parse_observer_keyset(
                &fs::read(keyset_file)
                    .map_err(|error| format!("read --keyset-file failed: {error}"))?,
            )
            .map_err(|error| format!("parse --keyset-file failed: {error}"))?;
            let mut envelopes = Vec::new();
            let mut unreadable = std::collections::BTreeMap::new();
            for pair in flags
                .windows(2)
                .filter(|pair| pair[0] == "--attestation-file")
            {
                // One unreadable file is one missing observer, not a failed bundle.
                match fs::read(&pair[1])
                    .map_err(|error| error.to_string())
                    .and_then(|bytes| {
                        serde_json::from_slice::<ObserverAttestationEnvelopeV1>(&bytes)
                            .map_err(|error| error.to_string())
                    }) {
                    Ok(envelope) => envelopes.push(envelope),
                    Err(error) => {
                        unreadable.insert(pair[1].clone(), error);
                    }
                }
            }
            let (feed, rejected) = bundle_validator_uptime_feed(&envelopes, &keyset, now_unix)?;
            let json = serde_json::to_string(&feed)
                .map_err(|error| format!("feed serialize failed: {error}"))?;
            let tmp = format!("{output_file}.tmp.{}", process::id());
            fs::write(&tmp, format!("{json}\n"))
                .and_then(|()| fs::rename(&tmp, output_file))
                .map_err(|error| format!("write --output-file failed: {error}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "bundled_observers": feed.observer_attestations.iter().map(|a| a.observer_id.clone()).collect::<Vec<_>>(),
                    "rejected_observers": rejected,
                    "unreadable_files": unreadable,
                    "validators": feed.validators.len(),
                    "window_end": feed.window_spec.window_end,
                })
            );
            Ok(())
        }
        "observer-uptime-verify" => {
            // Reads a feed the way a consumer must (spec section 4) and prints
            // the result. Exit 1 when the feed as a whole is refused.
            use postfiat_node::validator_uptime::{
                parse_observer_keyset, verify_validator_uptime_feed, ObserverKeysetV1,
                ValidatorUptimeFeedV1,
            };
            let feed_file = flag_value(flags, "--feed-file").ok_or("missing --feed-file")?;
            let keyset_file = flag_value(flags, "--keyset-file").ok_or("missing --keyset-file")?;
            let now_unix = match flag_value(flags, "--now-unix") {
                Some(raw) => raw
                    .parse::<i64>()
                    .map_err(|_| "--now-unix must be an integer".to_string())?,
                None => std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs() as i64),
            };
            // Observer id to the last `observed_at` this consumer accepted from it.
            let last_accepted: std::collections::BTreeMap<String, String> =
                match flag_value(flags, "--last-accepted-file") {
                    Some(path) if Path::new(path).exists() => {
                        serde_json::from_slice(&fs::read(path).map_err(|error| {
                            format!("read --last-accepted-file failed: {error}")
                        })?)
                        .map_err(|error| format!("parse --last-accepted-file failed: {error}"))?
                    }
                    _ => std::collections::BTreeMap::new(),
                };
            let feed: ValidatorUptimeFeedV1 = serde_json::from_slice(
                &fs::read(feed_file)
                    .map_err(|error| format!("read --feed-file failed: {error}"))?,
            )
            .map_err(|error| format!("schema: {error}"))?;
            let keyset: ObserverKeysetV1 = parse_observer_keyset(
                &fs::read(keyset_file)
                    .map_err(|error| format!("read --keyset-file failed: {error}"))?,
            )
            .map_err(|error| format!("parse --keyset-file failed: {error}"))?;
            let report = verify_validator_uptime_feed(&feed, &keyset, now_unix, &last_accepted)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report)
                    .map_err(|error| format!("verify report serialize failed: {error}"))?
            );
            Ok(())
        }
        "rpc" => run_rpc(flags),
        "help" | "--help" | "-h" => {
            print_usage();
            Ok(())
        }
        _ => unreachable!("run_cli_group_05 dispatch mismatch"),
    }
}
