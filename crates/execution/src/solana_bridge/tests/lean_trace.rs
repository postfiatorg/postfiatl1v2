//! Run behind cfg(test) so synthetic journals never need a public execution bypass.
use super::*;
use postfiat_types::{
    bridge_settlement_proof_v1, bridge_settlement_root_v1, SOLANA_EXCLUSION_PROOF,
};

#[test]
#[ignore = "trace producer run by lean_bridge_finality_conformance"]
fn bridge_finality_trace() {
    let (genesis, mut ledger, mut route, mut journal, _) = setup_root_genesis([0xab; 32]);
    let pins = route.profile.solana.as_mut().unwrap();
    install_pop_anchor(pins);
    let witness = pins.safety.as_ref().unwrap().ranked_pop_hex.as_str();
    let mut rows = Vec::new();
    for fault in ["valid", "pop", "duplicate", "rank", "table", "set"] {
        let mut candidate = pins.clone();
        let data = &mut candidate.safety.as_mut().unwrap().ranked_pop_hex;
        match fault {
            "valid" => (),
            "pop" => data.replace_range(416..608, &witness[112..304]),
            "duplicate" => data.replace_range(304..400, &witness[..96]),
            "rank" => *data = format!("{}{}", &witness[304..], &witness[..304]),
            "table" => candidate.anchor.known_key_table_hash = "ff".repeat(32),
            "set" => candidate.anchor.validator_set_hash = "ff".repeat(32),
            _ => unreachable!(),
        }
        let result = verify_solana_anchor(&candidate, &genesis.chain_id, 10);
        if fault == "valid" {
            result.as_ref().unwrap();
        }
        if fault == "duplicate" {
            assert!(result.as_ref().unwrap_err().contains("DuplicatePublicKey"));
        }
        if fault == "rank" {
            assert!(result.as_ref().unwrap_err().contains("NonCanonicalRank"));
        }
        rows.push(format!("-|anchor {fault}|{}|-", result.is_ok()));
    }
    for fault in [
        "valid", "genesis", "identity", "total", "set", "table", "both",
    ] {
        let mut candidate = mainnet_anchor();
        match fault {
            "valid" => (),
            "genesis" => candidate.genesis_hash = "01".repeat(32),
            "identity" => candidate
                .safety
                .as_mut()
                .unwrap()
                .ranked_keys_hex
                .replace_range(112..208, &format!("c0{}", "00".repeat(47))),
            "total" => {
                candidate.anchor.total_stake = "101".into();
                // This commitment opens with 101, but the listed stakes sum to 100.
                candidate.anchor.validator_set_hash =
                    "ce86045629906af55616677bb3378df760e923c7ad95ffa68fbed2eb70170f24".into();
            }
            "set" => candidate.anchor.validator_set_hash = "ff".repeat(32),
            "table" => candidate.anchor.known_key_table_hash = "ff".repeat(32),
            "both" => candidate.safety.as_mut().unwrap().ranked_pop_hex = witness.into(),
            _ => unreachable!(),
        }
        let ok = verify_solana_anchor(&candidate, "postfiat-testnet-1", 4096).is_ok();
        rows.push(format!("-|mainnet {fault}|{ok}|-"));
    }
    // Equal stakes use compressed key order. Exercise rank validation alone,
    // since modifying the stakes also changes the governed set commitment.
    use pfusdc_sol_ingress_program::certificate::{Validator, ValidatorSet};
    let mut tied: Vec<_> = hex_to_bytes(witness)
        .unwrap()
        .chunks_exact(152)
        .map(|row| Validator {
            pubkey: row[..48].try_into().unwrap(),
            stake: 50,
        })
        .collect();
    for order in ["ascending", "descending"] {
        let ok = ValidatorSet::new(tied.clone(), 100).is_ok();
        rows.push(format!("-|tie {order}|{ok}|-"));
        tied.reverse();
    }
    route.client = pins.anchor.clone();
    journal[8..40].copy_from_slice(&hex_to_bytes(&pins.anchor.validator_set_hash).unwrap());
    journal[40..56].copy_from_slice(&100u128.to_le_bytes());
    let mut deposits = Vec::new();
    for (label, expiry) in [(1, 11u64), (2, 11), (3, 20), (4, 20)] {
        let mut receipt = b"PFSOLRC2".to_vec();
        receipt.extend(hex_to_bytes(&pins.route_binding).unwrap());
        receipt.extend_from_slice(&journal[235 + 64..]);
        receipt[80..88].copy_from_slice(b"PFEXP001");
        receipt[88..96].copy_from_slice(&expiry.to_le_bytes());
        receipt[96] = label;
        let address = [label; 32];
        let id = pfusdc_sol_ingress_program::deposit_id(&[7; 32], &address, &receipt);
        let mut values = journal.clone();
        values[235..267].copy_from_slice(&id);
        values[267..299].copy_from_slice(&address);
        values[235 + 104..235 + 136].copy_from_slice(&receipt[80..112]);
        deposits.push((bytes_to_hex(&id), values, receipt));
    }
    ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
    let name = |id: &str| deposits.iter().position(|d| d.0 == id).unwrap() + 1;
    let snapshot = |s: &LedgerState| {
        let credits = s
            .vault_bridge_receipts
            .iter()
            .map(|r| {
                let d = r.solana_deposit_evidence.as_ref().unwrap();
                format!(
                    "{}.{}.{}",
                    name(&d.deposit_id),
                    r.created_at_height,
                    r.amount_atoms
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let excluded = s
            .solana_clients()
            .flat_map(|c| c.exclusions.values())
            .map(|l| {
                format!(
                    "{}.{}.{}",
                    name(&l.deposit_id),
                    l.expires_at_height,
                    l.excluded_at_height
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let balance: u64 = s.trustlines.iter().map(|t| t.balance).sum();
        format!(
            "{}:{balance}:{credits}:{excluded}",
            s.nav_assets[0].circulating_supply
        )
    };
    let rules = AssetExecutionCompatibility::strict()
        .with_pfusdc_arc_recovery_v1_activation_height(None, Some(10));
    for (action, height, id) in [
        ("pair", 10, 1),
        ("duplicate", 10, 1),
        ("mint", 10, 1),
        ("mint", 10, 1),
        ("retire", 10, 2),
        ("retire", 11, 1),
        ("mint", 11, 2),
        ("retire", 11, 2),
        ("refund", 11, 2),
        ("root", 11, 2),
        ("refund", 12, 2),
        ("retire", 12, 2),
        ("mint", 12, 2),
        ("mint", 12, 3),
        ("mint", 13, 3),
        ("mint", 16, 4),
    ] {
        if height >= 12 && route.profile.route_epoch == 1 {
            route.profile.route_epoch += 1;
            route.profile.activation_height = 12;
            ledger
                .additional_solana_routes
                .insert(route.profile.profile_hash().unwrap(), route.clone());
        }
        let before = ledger.clone();
        let (deposit_id, values, receipt) = &deposits[id - 1];
        let hash = route.profile.profile_hash().unwrap();
        let result = match action {
            "retire" => {
                let op = SolanaProofOperation {
                    submitter: format!("pf{}", "ab".repeat(32)),
                    proof_kind: SOLANA_EXCLUSION_PROOF.into(),
                    profile_hash: hash,
                    proof: receipt.clone(),
                    public_values: vec![id as u8; 32],
                };
                apply_proof(
                    &genesis,
                    &mut ledger,
                    &op,
                    height,
                    rules,
                    &[],
                    &mut Vec::new(),
                )
            }
            "refund" | "root" => {
                let leaf = &ledger.solana_route.as_ref().unwrap().exclusions[deposit_id];
                let leaves = [leaf.commitment().unwrap()];
                let proof = bridge_settlement_proof_v1(&leaves, 0, leaf.clone()).unwrap();
                let root = if action == "root" {
                    "ff".repeat(48)
                } else {
                    bridge_settlement_root_v1(&leaves).unwrap()
                };
                leaf.verify_refund(height, &root, &proof)
                    .map_err(|e| ("refund_rejected", e))
            }
            _ => {
                let mut batch = values.clone();
                if action != "mint" {
                    let other = if action == "pair" { 1 } else { 0 };
                    batch.extend_from_slice(&deposits[other].1[235..]);
                    batch[227..231].copy_from_slice(&2u32.to_le_bytes());
                    batch[231..235].copy_from_slice(&2u32.to_le_bytes());
                }
                credit_verified(
                    &genesis,
                    &mut ledger,
                    &route,
                    &hash,
                    &batch,
                    height,
                    rules,
                    &[],
                    &mut Vec::new(),
                )
            }
        };
        if result.is_err() {
            assert_eq!(ledger, before);
        }
        let status = result.err().map_or("ok", |e| e.0);
        rows.push(format!(
            "{}|sol {action} {height} {id}|{status}|{}",
            snapshot(&before),
            snapshot(&ledger)
        ));
    }
    std::fs::write(
        std::env::var_os("BRIDGE_SOLANA_TRACE").unwrap(),
        rows.join("\n"),
    )
    .unwrap();
}
