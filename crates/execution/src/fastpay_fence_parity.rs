// Included only in the recovery_v2 unit-test module to reuse its seeded network.
use super::*;
use postfiat_types::{
    FastPayCertificateV1, FastPayFenceOriginV1, FastPayOperationKindV1, FastPayRecoveryDecisionV1,
    OwnedObjectRef,
};
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

const SECOND: &str = "recovery-v2-second";

fn refs(inputs: &[OwnedObjectRef]) -> Vec<[u64; 2]> {
    inputs
        .iter()
        .map(|r| {
            let id = match r.id.as_str() {
                OBJECT => 42,
                SECOND => 43,
                other => panic!("unknown fixture input {other}"),
            };
            [id, r.version]
        })
        .collect()
}

fn first_difference(left: &[Value], right: &[Value]) -> Option<usize> {
    left.iter()
        .zip(right)
        .position(|(a, b)| a != b)
        .or_else(|| (left.len() != right.len()).then_some(left.len().min(right.len())))
}

#[test]
#[ignore = "requires lake build FastPayV3 with the pinned Lean toolchain"]
fn lean_rust_recovery_fence_parity() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lean = Command::new("lake")
        .current_dir(crate_dir.join("../../formal/lean/fastpay-v3"))
        .args(["env", "lean", "--run"])
        .arg(crate_dir.join("tests/fixtures/fastpay-fences/History.lean"))
        .output()
        .expect("run Lean fixture");
    assert!(
        lean.status.success(),
        "Lean failed: {} {}",
        String::from_utf8_lossy(&lean.stdout),
        String::from_utf8_lossy(&lean.stderr)
    );
    let model: Value = serde_json::from_slice(&lean.stdout).expect("Lean trace JSON");
    let net = net(6);
    let mut ledger = net.ledger.clone();
    ledger.owned_objects.push(postfiat_types::OwnedObject {
        id: SECOND.into(),
        version: 1,
        owner_pubkey_hex: net.alice.1.clone(),
        value: 50,
        asset: "PFT".into(),
    });
    let order_a = net.order(&net.bob, 1, 100, 110, 120);
    let mut order_c = net.order(&net.alice.1, 3, 100, 101, 102);
    order_c.inputs[0].id = SECOND.into();
    order_c.outputs[0].value = 49;
    order_c.recovery.lock_id = postfiat_types::fastpay_transfer_lock_id_v1(&order_c);
    let signed_a = net.signed(&order_a, &net.alice.0);
    let signed_c = net.signed(&order_c, &net.alice.0);
    let cert = net.certificate(&order_a, 0..5);
    let reveal = run(&mut ledger, &reveal_tx(&cert), 111, post());
    assert!(reveal.accepted, "{reveal:?}");
    assert!(ledger.fastpay_version_fences.is_empty());
    let attestations = (0..5)
        .map(|i| net.attest(&net.committee, i, &order_c))
        .collect();
    let mut original = None;
    for (stage, tx, height, expected_code) in [
        (
            "confirm",
            decision_tx(&signed_a, 120, vec![]),
            120,
            "fastpay_recovery_confirmed",
        ),
        (
            "replay",
            decision_tx(&signed_a, 121, vec![]),
            121,
            "fastpay_recovery_confirmed",
        ),
        (
            "cancel",
            decision_tx(&signed_c, 122, attestations),
            122,
            "fastpay_recovery_cancelled",
        ),
    ] {
        let receipt = run(&mut ledger, &tx, height, post());
        assert!(receipt.accepted, "{receipt:?}");
        assert_eq!(receipt.code, expected_code);
        let fences = &ledger.fastpay_version_fences;
        if let Some(first) = &original {
            assert_eq!(
                fences.first(),
                Some(first),
                "original full Rust fence at {stage}"
            );
        } else {
            original = Some(fences[0].clone());
        }
        let history: Vec<_> = fences.iter().map(|f| {
            let lock = if f.lock_id == order_a.recovery.lock_id { "A" } else {
                assert_eq!(f.lock_id, order_c.recovery.lock_id);
                "C"
            };
            let decision = match &f.decision {
                FastPayRecoveryDecisionV1::Confirmed {order_digest, certificate_digest} => {
                    assert_eq!(order_digest, &fastpay_transfer_order_digest_v3(&order_a));
                    assert_eq!(certificate_digest, &fastpay_transfer_certificate_digest_v3(&cert).unwrap());
                    assert_eq!(f.certificate, Some(FastPayCertificateV1::Transfer(cert.clone())));
                    "confirmed"
                }
                FastPayRecoveryDecisionV1::Cancelled => {
                    assert!(f.certificate.is_none());
                    "cancelled"
                }
            };
            json!({"lock":lock,"decision":decision,"transfer":f.operation == FastPayOperationKindV1::Transfer,
                "ordered":f.origin == FastPayFenceOriginV1::OrderedRecovery,"epoch":f.committee_epoch,
                "height":f.decided_at_height,"inputs":refs(&f.inputs),"next":refs(&f.next_versions)})
        }).collect();
        let expected = model[stage]["history"].as_array().expect("Lean history");
        assert_eq!(
            first_difference(expected, &history),
            None,
            "{stage}: Lean={expected:?} Rust={history:?}"
        );
        let version = ledger
            .owned_objects
            .iter()
            .find(|o| o.id == SECOND)
            .unwrap()
            .version;
        assert_eq!(model[stage]["cVersion"], json!(version));
        println!(
            "{stage}: Lean=Rust history={} C.version={version}",
            json!(history)
        );
        if stage == "cancel" {
            let reordered: Vec<Value> = serde_json::from_str(include_str!(
                "../tests/fixtures/fastpay-fences/reordered.json"
            ))
            .unwrap();
            assert_eq!(history.len(), 2);
            assert_eq!(reordered, [history[1].clone(), history[0].clone()]);
            assert_eq!(first_difference(expected, &reordered), Some(0));
            println!("reordered comparison: first mismatch at history[0], expected A, found C");
        }
    }
}
