//! Compare independently executed pre-state, action, outcome and post-state rows.
use postfiat_types::{ArcHeaderSyncV1, PfUsdcArcFinalityStateV1, PfUsdcArcIngressPublicValuesV1};
use std::{fs, path::Path, process::Command};

fn run(cmd: &mut Command) {
    let result = cmd.output().unwrap();
    assert!(
        result.status.success(),
        "{cmd:?}\n{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

// Encode every retained rotation, including both sets and the exact block hash.
// Height zero and ID zero denote the archived bootstrap, never a missing row.
fn arc_rows() -> Vec<String> {
    let mut table: PfUsdcArcFinalityStateV1 = serde_json::from_str(include_str!(
        "../../../docs/evidence/arc-mvp-20260828/arc-finality-bootstrap.json"
    ))
    .unwrap();
    let mut proof = PfUsdcArcIngressPublicValuesV1::from_canonical_bytes(include_bytes!(
        "../../../docs/evidence/arc-mvp-20260828/arc-ingress-execute/public-values.bin"
    ))
    .unwrap();
    let base = table.latest_block_height;
    let initial = table.validator_set_commitment.clone();
    let bootstrap_hash = table.latest_block_hash.clone();
    table.validator_era_floor = Some(base);
    let set = |n: u64| {
        if n == 0 {
            initial.clone()
        } else {
            format!("{n:064x}")
        }
    };
    let number = |value: &str| {
        if value == initial || value == bootstrap_hash {
            0
        } else {
            u64::from_str_radix(value, 16).unwrap()
        }
    };
    let snapshot = |t: &PfUsdcArcFinalityStateV1| {
        t.validate().unwrap();
        let history = t
            .authenticated_rotations
            .iter()
            .map(|r| {
                format!(
                    "{}.{}.{}.{}",
                    r.block_height - base,
                    number(&r.block_hash),
                    number(&r.validator_set_commitment_in),
                    number(&r.validator_set_commitment_out)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let pins = t
            .authenticated_headers
            .iter()
            .map(|(height, hash)| format!("{}.{}", height - base, number(hash)))
            .collect::<Vec<_>>()
            .join(",");
        let input = t
            .latest_block_validator_set_commitment_in
            .as_deref()
            .map(number)
            .unwrap_or_default();
        format!(
            "{}:{}.{}.{input}.{}:{history}:{pins}",
            t.validator_era_floor.unwrap() - base,
            t.latest_block_height - base,
            number(&t.latest_block_hash),
            number(&t.validator_set_commitment)
        )
    };
    let mut rows = Vec::new();
    let rotations = (1..=65).map(|i| ("sync", i * 2, i, i - 1, i % 65));
    let cases = rotations.chain([
        ("sync", 130, 65, 64, 0), // replay
        ("sync", 132, 66, 64, 1), // disconnected signer
        ("proof", 1, 1, 0, 0),    // bootstrap set recurs after eviction
        ("proof", 2, 1, 0, 1),    // evicted rotation
        ("proof", 3, 3, 1, 1),
        ("proof", 3, 3, 0, 0),
        ("proof", 4, 2, 1, 2),
        ("proof", 4, 9, 1, 2),
        ("proof", 130, 65, 64, 0),
        ("proof", 130, 65, 0, 0),
        ("proof", 131, 66, 0, 0),
        ("proof", 131, 67, 0, 0),
        ("sync", 132, 67, 0, 1),
        ("proof", 131, 66, 0, 0),
        ("proof", 131, 67, 0, 0),
        ("proof", 131, 66, 1, 1),
        ("sync", 387, 68, 1, 1),
        ("proof", 131, 66, 0, 0),
        ("sync", 388, 69, 1, 1),
        ("proof", 131, 66, 0, 0),
        ("proof", 132, 67, 0, 1),
        ("sync", 389, 70, 1, 1),
        ("proof", 132, 67, 0, 1),
    ]);
    for (op, height, hash, input, output) in cases {
        let before = snapshot(&table);
        let ok = if op == "sync" {
            table
                .sync_header(
                    &ArcHeaderSyncV1 {
                        chain_id: table.arc_chain_id,
                        height: base + height,
                        hash: format!("{hash:064x}"),
                        validators_in: set(input),
                        validators_out: set(output),
                    },
                    true,
                )
                .is_ok()
        } else {
            proof.arc_block_height = base + height;
            proof.arc_block_hash = format!("{hash:064x}");
            proof.validator_set_commitment_in = set(input);
            proof.validator_set_commitment_out = set(output);
            table.verify_and_admit(&proof).is_ok()
        };
        rows.push(format!(
            "{before}|arc {op} {height} {hash} {input} {output}|{ok}|{}",
            snapshot(&table)
        ));
    }
    rows
}

// Controlled-route accounting after a primary subscription. Ethereum proof
// verification is exercised separately by the Beacon trace.
fn ledger_rows() -> Vec<String> {
    use postfiat_bridge::*;
    let config = PftlUniswapRouteConfig {
        schema: "postfiat-pftl-uniswap-route-config-v1".to_string(),
        route_id: "pftl-a666-ethereum-wA666-usdc-v1".to_string(),
        route_family: PFTL_UNISWAP_ROUTE_FAMILY_PRIMARY_MINT.to_string(),
        native_nav_asset_id: "a".repeat(96),
        settlement_asset_id: "8".repeat(96),
        wrapped_navcoin_token: "0x1111111111111111111111111111111111111111".to_string(),
        handoff_controller: "0x2222222222222222222222222222222222222222".to_string(),
        settlement_adapter: "0x3333333333333333333333333333333333333333".to_string(),
        verifier_mode: "threshold-controlled".to_string(),
        route_trust_class: ROUTE_TRUST_CLASS_CONTROLLED.to_string(),
        uniswap_pool_id_or_path:
            "0x4444444444444444444444444444444444444444444444444444444444444444".to_string(),
        router: "0x5555555555555555555555555555555555555555".to_string(),
        failure_behavior: "refund_unconsumed_pftl_packet".to_string(),
        route_supply_cap_atoms: 10_000_000,
        packet_notional_cap_atoms: 1_000_000,
        seed_nav_epoch: 7,
        seed_usdc_atoms: 100_000_000,
        seed_wrapped_navcoin_atoms: 100_000,
        lp_recipient: "0x6666666666666666666666666666666666666666".to_string(),
        lp_custody_policy: "controlled_launch_lp".to_string(),
    };
    let mut ledger = pftl_uniswap_bridge_ledger_from_config(&config, 1, 7, 64).unwrap();
    let wallet = "pf124071fd53a12ca4556b7aa1f5ec98b585e73468";
    pftl_uniswap_apply_primary_subscription(
        &mut ledger,
        PftlUniswapPrimarySubscriptionRequest {
            route_id: config.route_id.clone(),
            source_wallet: wallet.into(),
            settlement_asset_id: config.settlement_asset_id,
            subscription_nonce: "0".repeat(64),
            quote: PrimarySubscriptionQuoteInput {
                settlement_value_atoms: 100_000,
                nav_price_settlement_atoms_per_nav_atom: 1000,
                pricing_nav_epoch: 7,
                pricing_reserve_packet_hash: "e".repeat(96),
            },
        },
    )
    .unwrap();
    let snapshot = |s: &PftlUniswapBridgeLedger| {
        validate_pftl_uniswap_bridge_ledger(s).unwrap();
        let status = |id: &str| match s.export_packets.get(&id.repeat(96)).map(|p| &p.status) {
            None => '-',
            Some(PftlUniswapExportPacketStatus::SourceDebited) => 'D',
            Some(PftlUniswapExportPacketStatus::DestinationConsumed) => 'C',
            Some(PftlUniswapExportPacketStatus::SourceRefunded) => 'R',
        };
        format!(
            "{}:{}:{}:{}{}:{}",
            s.pftl_spendable_supply_atoms,
            s.outstanding_bridge_claims_atoms,
            s.ethereum_spendable_supply_atoms,
            status("1"),
            status("2"),
            s.export_nonces.len()
        )
    };
    let mut rows = Vec::new();
    for (op, id, n) in [
        ("export", "1", 1),
        ("export", "1", 2),
        ("export", "2", 1),
        ("refund", "1", 19),
        ("refund", "1", 20),
        ("consume", "1", 0),
        ("export", "2", 2),
        ("consume", "2", 0),
        ("consume", "2", 0),
        ("refund", "2", 20),
    ] {
        let before = snapshot(&ledger);
        let packet_hash = id.repeat(96);
        let result = match op {
            "export" => pftl_uniswap_export_debit(
                &mut ledger,
                PftlUniswapExportDebitRequest {
                    route_id: config.route_id.clone(),
                    packet_hash,
                    nonce: n.to_string().repeat(64),
                    source_wallet: wallet.into(),
                    ethereum_recipient: config.lp_recipient.clone(),
                    amount_atoms: 40,
                    source_height: 10,
                    destination_deadline_seconds: 1_924_992_000,
                    refund_not_before_height: 20,
                },
            ),
            "consume" => pftl_uniswap_mark_destination_consumed(&mut ledger, &packet_hash),
            "refund" => pftl_uniswap_refund_source(
                &mut ledger,
                PftlUniswapRefundRequest {
                    non_consumption_proof_hash:
                        postfiat_types::pftl_uniswap_non_consumption_proof_hash(
                            &config.route_id,
                            &packet_hash,
                            20,
                        )
                        .unwrap(),
                    packet_hash,
                    current_height: n,
                },
            ),
            _ => unreachable!(),
        };
        rows.push(format!(
            "{before}|ledger {op} {id} {n}|{}|{}",
            result.is_ok(),
            snapshot(&ledger)
        ));
    }
    rows
}

#[test]
fn rust_trace_matches_lean_and_mutations_are_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let solana = dir.path().join("solana");
    let beacon = dir.path().join("beacon");
    // The post-SP1 execution paths are private. Only the library test binary
    // can drive them with fixture journals. --lib prevents recursion.
    run(Command::new(env!("CARGO"))
        .args([
            "test",
            "--locked",
            "-p",
            "postfiat-execution",
            "--lib",
            "bridge_finality_trace",
            "--",
            "--ignored",
        ])
        .env("BRIDGE_SOLANA_TRACE", &solana)
        .env("BRIDGE_BEACON_TRACE", &beacon));
    let mut rows = vec![
        fs::read_to_string(solana).unwrap(),
        fs::read_to_string(beacon).unwrap(),
    ];
    rows.extend(arc_rows());
    rows.extend(ledger_rows());
    let actual = rows.join("\n") + "\n";

    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/lean/bridge-finality");
    run(Command::new("lake").current_dir(&package).args([
        "build",
        "--wfail",
        "bridge_finality_check",
    ]));
    let trace = dir.path().join("bridge.trace");
    let check = |data: &str| {
        fs::write(&trace, data).unwrap();
        Command::new(package.join(".lake/build/bin/bridge_finality_check"))
            .arg("--trace")
            .arg(&trace)
            .output()
            .unwrap()
    };
    let result = check(&actual);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        format!("matched {} transitions", actual.lines().count())
    );
    for (from, to) in [
        (
            "|ledger consume 2 0|true|60:0:40:",
            "|ledger consume 2 0|true|60:0:80:",
        ),
        ("|sol mint 10 1|ok|5000000:", "|sol mint 10 1|ok|5000001:"),
        ("|sol mint 16 4|solana_mint_cap|", "|sol mint 16 4|ok|"),
        ("|beacon node 21|false|", "|beacon node 21|true|"),
        ("|arc proof 3 3 1 1|false|", "|arc proof 3 3 1 1|true|"),
        (
            "|arc proof 131 66 0 0|true|4:387.",
            "|arc proof 131 66 0 0|false|4:387.",
        ),
        (
            "|arc proof 131 66 0 0|false|4:388.",
            "|arc proof 131 66 0 0|true|4:388.",
        ),
        (
            "|arc sync 130 65 64 0|true|2:",
            "|arc sync 130 65 64 0|true|0:",
        ),
    ] {
        let row = actual
            .lines()
            .position(|s| s.contains(from))
            .unwrap_or_else(|| panic!("missing mutation target {from}"))
            + 1;
        let bad = check(&actual.replacen(from, to, 1));
        let error = String::from_utf8(bad.stderr).unwrap();
        assert!(
            !bad.status.success() && error.contains(&format!("trace mismatch at row {row}:")),
            "{error}"
        );
        println!("rejected mutation at row {row} ({from})");
    }
    println!(
        "bridge-finality differential oracle passed ({} transitions)",
        actual.lines().count()
    );
}
