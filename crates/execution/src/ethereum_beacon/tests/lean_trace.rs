use super::*;
use postfiat_crypto_provider::hex_to_bytes;
use serde_json::Value;

fn word<const N: usize>(v: &Value) -> [u8; N] {
    hex_to_bytes(&v.as_str().unwrap()[2..])
        .unwrap()
        .try_into()
        .unwrap()
}

fn nodes(v: &Value) -> Vec<Vec<u8>> {
    v["mpt_proof"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| hex_to_bytes(&n.as_str().unwrap()[2..]).unwrap())
        .collect()
}

#[test]
#[ignore = "trace producer run by lean_bridge_finality_conformance"]
fn bridge_finality_trace() {
    let (root, proof, event) = consumption_fixture();
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/mainnet-deposit.json"
    ))
    .unwrap();
    let state =
        word(&fixture["helios"]["finality_update"]["finalized_header"]["execution"]["state_root"]);
    let vault = &fixture["vault_storage"];
    let mut registry = registry();
    let snapshot = |r: &BeaconHeaderRegistry| {
        let headers = r
            .headers
            .values()
            .rev()
            .map(|entry| {
                let h = entry.header();
                let receipt = if h.receipts_root == root {
                    1
                } else {
                    assert_eq!(h.receipts_root, [4; 32]);
                    4
                };
                assert_eq!(
                    *h,
                    BeaconHeader {
                        state_root: if h.block_number == 21 { state } else { [3; 32] },
                        receipts_root: h.receipts_root,
                        ..candidate(h.finalized.slot, h.block_number)
                    }
                );
                format!("{}.{}.{}", h.finalized.slot, h.block_number, receipt)
            })
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(r.anchor(), anchor(r.anchor().slot));
        format!("{}:{}:{headers}", r.anchor().slot, r.last_block)
    };
    let mut rows = Vec::new();
    for (action, block) in [
        ("read", 20),
        ("invalid", 21),
        ("commit", 21),
        ("commit", 21),
        ("read", 21),
        ("key", 21),
        ("node", 21),
        ("amount", 21),
        ("storage", 21),
        ("slot", 21),
        ("address", 21),
        ("commit", 22),
        ("read", 22),
        ("storage", 22),
        ("read", 21),
        ("commit", 23),
        ("read", 21),
        ("commit", 21),
    ] {
        let before = snapshot(&registry);
        let header = BeaconHeader {
            state_root: if block == 21 { state } else { [3; 32] },
            receipts_root: if block == 21 { root } else { [4; 32] },
            ..candidate(block - 10, block)
        };
        let ok = match action {
            "commit" => commit(&mut registry, header).is_ok(),
            "invalid" => registry.update(header, &[], &[]).is_ok(),
            "storage" | "slot" | "address" => {
                let address = if action == "address" {
                    [0; 20]
                } else {
                    word(&vault["address"])
                };
                let slot = &vault["storage_slots"][0];
                let key = if action == "slot" {
                    [1; 32]
                } else {
                    word(&slot["key"])
                };
                let mut expected = [0; 32];
                expected[24..].copy_from_slice(&1_000_000u64.to_be_bytes());
                registry
                    .get_header(block)
                    .unwrap()
                    .verify_account(address, &nodes(vault))
                    .and_then(|a| a.verify_storage(key, &nodes(slot)))
                    .is_ok_and(|v| v == expected)
            }
            _ => {
                let mut p = proof.clone();
                let mut e = event.clone();
                match action {
                    "key" => p.transaction_index = 1,
                    "node" => p.proof_nodes_rlp[0][4] ^= 1,
                    "amount" => e.mint_amount_atoms += 1,
                    "read" => (),
                    _ => unreachable!(),
                }
                verify_beacon_navcoin_event(
                    &registry,
                    block,
                    &p,
                    0,
                    ExpectedNavcoinEvent::Consumption(&e),
                )
                .is_ok()
            }
        };
        rows.push(format!(
            "{before}|beacon {action} {block}|{ok}|{}",
            snapshot(&registry)
        ));
    }
    std::fs::write(
        std::env::var_os("BRIDGE_BEACON_TRACE").unwrap(),
        rows.join("\n"),
    )
    .unwrap();
}
