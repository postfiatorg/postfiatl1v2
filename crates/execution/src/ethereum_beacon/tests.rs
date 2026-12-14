use super::*;
use crate::{tests::p0_ethereum_receipt_proof, verify_beacon_navcoin_event, ExpectedNavcoinEvent};
use postfiat_bridge::{ethereum_keccak256, PacketConsumedEventV2};

fn anchor(slot: u64) -> BeaconAnchor {
    BeaconAnchor {
        slot,
        beacon_root: [slot as u8; 32],
        sync_committee_root: [9; 32],
    }
}

fn registry() -> BeaconHeaderRegistry {
    BeaconHeaderRegistry::new([1; 32], anchor(10), 20, NonZeroUsize::new(2).unwrap()).unwrap()
}

fn candidate(slot: u64, block_number: u64) -> BeaconHeader {
    BeaconHeader {
        finalized: anchor(slot),
        block_number,
        state_root: [3; 32],
        receipts_root: [4; 32],
        parent_hash: [5; 32],
    }
}

// Exercise the state transition after verification without manufacturing a
// Groth16 proof. Only update() is available to production callers.
fn commit(registry: &mut BeaconHeaderRegistry, header: BeaconHeader) -> Result<(), HeaderError> {
    registry.verify_and_commit(header, &[], |_, _| Ok(()))
}

#[test]
fn no_bootstrap_reads_or_unverified_updates() {
    let mut r = registry();
    assert!(r.get_header(20).is_none());
    for proof in [vec![], vec![0; 356], vec![0; 4097]] {
        assert_eq!(
            r.update(candidate(11, 21), &[], &proof),
            Err(HeaderError::InvalidProof)
        );
        assert_eq!(r, registry());
    }
    let mut empty = candidate(11, 21);
    empty.receipts_root = [0; 32];
    assert_eq!(commit(&mut r, empty), Err(HeaderError::InvalidHeader));
    assert_eq!(r, registry());
}

#[test]
fn replay_conflict_and_independent_rollbacks_are_atomic() {
    let mut r = registry();
    let first = candidate(15, 21);
    commit(&mut r, first).unwrap();
    let conflict = BeaconHeader {
        state_root: [8; 32],
        ..first
    };
    for bad in [
        first,
        conflict,
        candidate(14, 26),
        candidate(16, 20),
        candidate(15, 26),
        candidate(16, 21),
    ] {
        assert_eq!(commit(&mut r, bad), Err(HeaderError::NonMonotonic));
        assert_eq!(r.anchor(), first.finalized);
        assert_eq!(r.get_header(21).unwrap().header(), &first);
        assert_eq!(r.headers.len(), 1);
    }
}

#[test]
fn header_retention_does_not_allow_reintroducing_evicted_blocks() {
    let mut r = registry();
    for n in 1..=3 {
        commit(&mut r, candidate(10 + n, 20 + n)).unwrap();
    }
    assert!(r.get_header(21).is_none());
    assert!(r.get_header(22).is_some());
    assert!(r.get_header(23).is_some());
    assert_eq!(
        commit(&mut r, candidate(11, 21)),
        Err(HeaderError::NonMonotonic)
    );
}

#[test]
fn journal_binds_current_anchor_committee_and_both_roots() {
    let mut r = registry();
    let first = candidate(11, 21);
    let second = candidate(12, 22);
    let stale = second.public_values(&r.anchor());
    commit(&mut r, first).unwrap();
    let expected = second.public_values(&first.finalized);
    assert_ne!(stale, expected);
    for bad in [
        BeaconHeader {
            state_root: [7; 32],
            ..second
        },
        BeaconHeader {
            receipts_root: [7; 32],
            ..second
        },
        BeaconHeader {
            block_number: 23,
            ..second
        },
        BeaconHeader {
            finalized: anchor(13),
            ..second
        },
    ] {
        assert_ne!(bad.public_values(&first.finalized), expected);
    }
    let wrong = BeaconAnchor {
        sync_committee_root: [5; 32],
        ..first.finalized
    };
    assert_ne!(second.public_values(&wrong), expected);
    r.verify_and_commit(second, &[], |key, journal| {
        assert_eq!(key, format!("0x{}", "01".repeat(32)));
        assert_eq!(journal, expected);
        Ok(())
    })
    .unwrap();
}

mod lean_trace;

fn consumption_fixture() -> ([u8; 32], EthereumReceiptProofV1, PacketConsumedEventV2) {
    let event = PacketConsumedEventV2 {
        controller: [5; 20],
        packet_digest: [6; 32],
        source_packet_commitment: [7; 32],
        source_receipt_commitment: [8; 32],
        recipient: [9; 20],
        mint_amount_atoms: 42,
    };
    let mut data = [0; 64];
    data[12..32].copy_from_slice(&event.recipient);
    data[56..].copy_from_slice(&event.mint_amount_atoms.to_be_bytes());
    let (receipts_root, proof) = p0_ethereum_receipt_proof(
        event.controller,
        &[
            ethereum_keccak256(b"PacketConsumed(bytes32,bytes32,bytes32,address,uint256)"),
            event.packet_digest,
            event.source_packet_commitment,
            event.source_receipt_commitment,
        ],
        &data,
    );
    (receipts_root, proof, event)
}

#[test]
fn navcoin_reads_retained_header_and_rejects_wrong_root_key_node_and_fields() {
    let mut r = registry();
    let (receipts_root, proof, mut event) = consumption_fixture();
    commit(
        &mut r,
        BeaconHeader {
            receipts_root,
            ..candidate(11, 21)
        },
    )
    .unwrap();
    commit(&mut r, candidate(13, 22)).unwrap();
    let check = |block, p: &EthereumReceiptProofV1, e: &PacketConsumedEventV2| {
        verify_beacon_navcoin_event(&r, block, p, 0, ExpectedNavcoinEvent::Consumption(e))
    };
    check(21, &proof, &event).unwrap();
    assert!(check(22, &proof, &event).is_err());
    assert!(check(23, &proof, &event).is_err());
    let mut forged = proof.clone();
    forged.proof_nodes_rlp[0][4] ^= 1;
    assert!(check(21, &forged, &event).is_err());
    let mut wrong_key = proof.clone();
    wrong_key.transaction_index = 1;
    assert!(check(21, &wrong_key, &event).is_err());
    event.mint_amount_atoms += 1;
    assert!(check(21, &proof, &event).is_err());
    assert_eq!(r.anchor(), anchor(13));
}

#[test]
fn cancellation_is_bound_to_its_block_and_exact_refund() {
    use postfiat_bridge::{packet_cancelled_v2_topic, PacketCancelledEventV2};
    let mut event = PacketCancelledEventV2 {
        controller: [1; 20],
        packet_digest: [2; 32],
        source_packet_commitment: [3; 32],
        route_id_commitment: [4; 32],
        source_receipt_commitment: [5; 32],
        sender_commitment: [6; 32],
        ethereum_recipient: [7; 20],
        asset_commitment: [8; 32],
        settlement_asset_commitment: [9; 32],
        refund_amount_atoms: 20,
        settlement_value_atoms: 30,
        deadline: 40,
        cancelled_at: 41,
        cancelled_block_height: 21,
    };
    let mut data = [0; 320];
    data[..32].fill(5);
    data[32..64].fill(6);
    data[76..96].fill(7);
    data[96..128].fill(8);
    data[128..160].fill(9);
    for (i, value) in [20, 30, 40, 41, 21].into_iter().enumerate() {
        data[191 + i * 32] = value;
    }
    let (receipts_root, proof) = p0_ethereum_receipt_proof(
        event.controller,
        &[
            packet_cancelled_v2_topic(),
            event.packet_digest,
            event.source_packet_commitment,
            event.route_id_commitment,
        ],
        &data,
    );
    let mut r = registry();
    for (slot, block) in [(11, 21), (12, 22)] {
        commit(
            &mut r,
            BeaconHeader {
                receipts_root,
                ..candidate(slot, block)
            },
        )
        .unwrap();
    }
    let check = |block, e: &PacketCancelledEventV2| {
        verify_beacon_navcoin_event(&r, block, &proof, 0, ExpectedNavcoinEvent::Cancellation(e))
    };
    check(21, &event).unwrap();
    assert!(check(22, &event).is_err());
    event.refund_amount_atoms += 1;
    assert!(check(21, &event).is_err());
}

#[test]
fn return_is_bound_to_controller_and_recipient() {
    use postfiat_bridge::ReturnBurnedEventV2;
    let mut event = ReturnBurnedEventV2 {
        controller: [1; 20],
        return_burn_id: [2; 32],
        ethereum_sender: [3; 20],
        return_nonce: [4; 32],
        pftl_recipient: "pft".into(),
        amount_atoms: 42,
    };
    let mut data = [0; 128];
    data[31] = 64;
    data[63] = 42;
    data[95] = 3;
    data[96..99].copy_from_slice(b"pft");
    let mut sender = [0; 32];
    sender[12..].copy_from_slice(&event.ethereum_sender);
    let (receipts_root, proof) = p0_ethereum_receipt_proof(
        event.controller,
        &[
            ethereum_keccak256(b"ReturnBurned(bytes32,address,bytes32,string,uint256)"),
            event.return_burn_id,
            sender,
            event.return_nonce,
        ],
        &data,
    );
    let mut r = registry();
    commit(
        &mut r,
        BeaconHeader {
            receipts_root,
            ..candidate(11, 21)
        },
    )
    .unwrap();
    let check = |e: &ReturnBurnedEventV2| {
        verify_beacon_navcoin_event(&r, 21, &proof, 0, ExpectedNavcoinEvent::Return(e))
    };
    check(&event).unwrap();
    event.controller[0] ^= 1;
    assert!(check(&event).is_err());
    event.controller[0] ^= 1;
    event.pftl_recipient.push('x');
    assert!(check(&event).is_err());
}

#[test]
fn parent_batch_authenticates_intermediate_roots_and_commits_atomically() {
    let mut r = registry();
    let before = r.state_commitment();
    // Minimal synthetic header using the Ethereum parent, state, receipts
    // and number positions. The other fields are opaque to the hash walk.
    let mut fields = vec![vec![0x80]; 16];
    for (i, byte) in [(0, 1), (3, 2), (5, 3)] {
        fields[i] = [vec![0xa0], vec![byte; 32]].concat();
    }
    fields[8] = vec![21];
    let payload = fields.concat();
    let parent = [vec![0xf8, payload.len() as u8], payload].concat();
    let checkpoint = BeaconHeader {
        parent_hash: ethereum_keccak256(&parent),
        ..candidate(13, 22)
    };
    let mut forged = parent.clone();
    forged[4] ^= 1;
    for invalid in [vec![], vec![forged], vec![parent.clone(), parent.clone()]] {
        assert_eq!(
            r.verify_and_commit(checkpoint, &invalid, |_, _| Ok(())),
            Err(HeaderError::InvalidAncestry)
        );
    }
    let batch = [parent];
    assert_eq!(
        r.update(checkpoint, &batch, &[0; 356]),
        Err(HeaderError::InvalidProof)
    );
    assert_eq!(before, r.state_commitment());
    r.verify_and_commit(checkpoint, &batch, |_, _| Ok(()))
        .unwrap();
    let intermediate = r.get_header(21).unwrap().header();
    assert_eq!(intermediate.finalized, checkpoint.finalized);
    assert_eq!(intermediate.state_root, [2; 32]);
    assert_eq!(intermediate.receipts_root, [3; 32]);
    assert_ne!(before, r.state_commitment());
    assert_eq!(r.get_header(22).unwrap().header(), &checkpoint);
    assert_eq!(
        commit(&mut r, candidate(14, 21)),
        Err(HeaderError::NonMonotonic)
    );
}
