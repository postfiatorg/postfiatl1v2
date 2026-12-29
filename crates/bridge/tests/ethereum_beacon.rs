use postfiat_bridge::ethereum_beacon::{BeaconAnchor, BeaconHeader};
use postfiat_crypto_provider::hex_to_bytes;
use serde_json::Value;

fn root(hex: &str) -> [u8; 32] {
    hex_to_bytes(hex.trim_start_matches("0x"))
        .unwrap()
        .try_into()
        .unwrap()
}

#[test]
fn archived_mainnet_finality_commits_both_execution_roots() {
    // The Helios verifier at 8a59736d0 produced the SSZ roots and the golden
    // journal from this fixture. The bridge owns the wire format, not finality.
    let deposit: Value = serde_json::from_str(include_str!(
        "../../../programs/pfusdc-eth-mainnet-ingress/tests/fixtures/mainnet-deposit.json"
    ))
    .unwrap();
    let helios = &deposit["helios"];
    let before = &helios["store"]["finalized_header"];
    let after = &helios["finality_update"]["finalized_header"];
    let execution = &after["execution"];
    let prior = BeaconAnchor {
        slot: before["beacon"]["slot"].as_str().unwrap().parse().unwrap(),
        beacon_root: root("75fbd06667b3cb1ef5e656167a2ebb023e755d1e1672cfac4eda9eae21a14e7c"),
        sync_committee_root: root(
            "428f231180e11920e9ccf16613e8a5438d5b005ace78fd5604ec16de6894390e",
        ),
    };
    let header = BeaconHeader {
        finalized: BeaconAnchor {
            slot: after["beacon"]["slot"].as_str().unwrap().parse().unwrap(),
            beacon_root: root("446f82d95abad3168477c9f5a15c3181575bbcbd47c9c1c72733e5b701878a1d"),
            sync_committee_root: prior.sync_committee_root,
        },
        block_number: execution["block_number"].as_str().unwrap().parse().unwrap(),
        state_root: root(execution["state_root"].as_str().unwrap()),
        receipts_root: root(execution["receipts_root"].as_str().unwrap()),
        parent_hash: root(execution["parent_hash"].as_str().unwrap()),
    };
    assert!(prior.slot < header.finalized.slot);
    assert_eq!(header.finalized.slot, 14_861_312);
    assert_eq!(header.block_number, 25_624_516);
    let journal = header.public_values(&prior);
    assert_eq!(journal.len(), 283);
    let expected = include_str!("fixtures/mainnet-beacon-journal.hex")
        .lines()
        .collect::<String>();
    assert_eq!(journal, hex_to_bytes(&expected).unwrap());
}
