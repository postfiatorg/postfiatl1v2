//! Real signed operations against the independent FastPayV3.Conformance replay.
//! Numeric IDs name keys, opaque hashes and full certificate bodies. The two
//! sides order objects by ID because Rust removes spent inputs by swap_remove.
use postfiat_crypto_provider::{
    bytes_to_hex, ml_dsa_65_keygen_from_seed, ml_dsa_65_sign_with_context, MlDsa65KeyPair,
};
use postfiat_execution::{
    self as execution, fastlane_primary::execute_fastlane_primary_transaction_with_compatibility,
    AssetExecutionCompatibility, FastPayRecoveryVerificationContext, OWNED_TRANSFER_CONTEXT_V3,
};
use postfiat_types::{
    self as types, FastLanePrimaryOperationV1 as Op, FastPayCertificateV1 as Certificate,
    FastPayFenceOriginV1 as Origin, LedgerState, OwnedTransferCertificateV3 as Transfer,
};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

struct Fixture {
    initial: LedgerState,
    certs: BTreeMap<u64, Transfer>,
    ids: BTreeMap<String, u64>,
    alice: String,
    bob: String,
}

impl Fixture {
    fn new() -> Self {
        let owner = ml_dsa_65_keygen_from_seed(&[11; 32]);
        let alice = bytes_to_hex(&owner.public_key);
        let bob = bytes_to_hex(&ml_dsa_65_keygen_from_seed(&[12; 32]).public_key);
        let keys: Vec<_> = (0..4)
            .map(|i| {
                (
                    format!("validator-{i}"),
                    ml_dsa_65_keygen_from_seed(&[50 + i; 32]),
                )
            })
            .collect();
        let committee = types::FastPayRecoveryCommitteeV1::from_public_keys(
            "fastpay-v3-execution".into(),
            "11".repeat(48),
            3,
            7,
            90,
            110,
            keys.iter()
                .map(|(id, k)| (id.clone(), bytes_to_hex(&k.public_key)))
                .collect(),
        )
        .unwrap();
        let mut initial = LedgerState::empty();
        initial.fastpay_recovery_policy = Some(types::FastPayRecoveryPolicyV1 {
            schema: types::FASTPAY_RECOVERY_POLICY_SCHEMA_V1.into(),
            activation_height: 90,
            max_validity_blocks: 20,
            max_recovery_blocks: 20,
            retired_schemes: Default::default(),
        });
        initial.fastpay_recovery_committees.push(committee.clone());
        initial.accounts.push(types::Account {
            address: "alice".into(),
            balance: 100,
            sequence: 0,
            public_key_hex: None,
            flags: 0,
            root_authority: None,
        });
        let mut ids = BTreeMap::new();
        let mut certs = BTreeMap::new();
        for n in 1..=5 {
            let id = format!("input-{n}");
            let version = if n == 1 { 7 } else { 1 };
            ids.insert(id.clone(), n);
            initial.owned_objects.push(types::OwnedObject {
                id: id.clone(),
                version,
                owner_pubkey_hex: alice.clone(),
                owner_address: None,
                value: 100,
                asset: "PFT".into(),
            });
            let (start, expiry, close) = match n {
                2 => (100, 110, 130),
                3 => (110, 130, 140),
                _ => (100, 110, 120),
            };
            let mut order = types::OwnedTransferOrderV3 {
                domain: committee.certificate_domain(),
                recovery: types::FastPayOrderRecoveryV1 {
                    schema: types::FASTPAY_ORDER_RECOVERY_SCHEMA_V1.into(),
                    committee_epoch: 7,
                    owner_key_epoch: None,
                    valid_from_height: start,
                    expires_at_height: expiry,
                    recovery_closes_at_height: close,
                    lock_id: "00".repeat(48),
                },
                inputs: vec![types::OwnedObjectRef { id, version }],
                outputs: vec![types::OwnedOutputSpec {
                    owner_pubkey_hex: bob.clone(),
                    value: 99,
                    asset: "PFT".into(),
                }],
                fee: 1,
                nonce: n,
                memos: vec![],
            };
            order.recovery.lock_id = types::fastpay_transfer_lock_id_v1(&order);
            let output =
                execution::owned_transfer_output_objects(&alice, n, &order.outputs).remove(0);
            assert!(ids.insert(output.id, 10 + n).is_none());
            let bytes = execution::owned_transfer_v3_signing_bytes(&order);
            let sign = |key: &MlDsa65KeyPair| {
                bytes_to_hex(
                    &ml_dsa_65_sign_with_context(
                        &key.private_key,
                        &bytes,
                        OWNED_TRANSFER_CONTEXT_V3,
                    )
                    .unwrap(),
                )
            };
            certs.insert(
                n,
                Transfer {
                    order,
                    owner_pubkey_hex: alice.clone(),
                    owner_signature_hex: sign(&owner),
                    votes: keys[..committee.quorum]
                        .iter()
                        .map(|(id, k)| types::OwnedTransferVote {
                            validator_id: id.clone(),
                            signature_hex: sign(k),
                        })
                        .collect(),
                },
            );
        }
        Self {
            initial,
            certs,
            ids,
            alice,
            bob,
        }
    }

    // Bind each abbreviated row to its exact signed body, lock and digests.
    fn identify(&self, body: &Certificate, lock: &str, order: &str, digest: &str) -> u64 {
        let Certificate::Transfer(c) = body else {
            panic!("unexpected unwrap")
        };
        let n = c.order.nonce;
        assert_eq!(c, &self.certs[&n]);
        assert_eq!(lock, c.order.recovery.lock_id);
        assert_eq!(order, execution::fastpay_transfer_order_digest_v3(&c.order));
        assert_eq!(
            digest,
            execution::fastpay_transfer_certificate_digest_v3(c).unwrap()
        );
        n
    }

    fn state(&self, s: &LedgerState) -> String {
        assert_eq!(s.accounts.len(), 1);
        let account = &s.accounts[0];
        assert_eq!(account.address, "alice");
        let mut objects = Vec::new();
        let mut live = account.balance;
        for o in &s.owned_objects {
            let id = self.ids[&o.id];
            let owner = if o.owner_pubkey_hex == self.alice {
                1
            } else {
                assert_eq!(o.owner_pubkey_hex, self.bob);
                2
            };
            assert_eq!(o.asset, "PFT");
            assert!(o.owner_address.is_none());
            live += o.value;
            objects.push((id, format!("{id}.{}:{owner}:{}:0", o.version, o.value)));
        }
        objects.sort_unstable();
        let objects = objects
            .into_iter()
            .map(|(_, v)| v)
            .collect::<Vec<_>>()
            .join(",");
        let mut reveals = Vec::new();
        for r in &s.fastpay_recovery_reveals {
            assert_eq!(r.schema, types::FASTPAY_RECOVERY_REVEAL_SCHEMA_V1);
            let n = self.identify(
                &r.certificate,
                &r.lock_id,
                &r.order_digest,
                &r.certificate_digest,
            );
            reveals.push(format!("{n}@{}", r.revealed_at_height));
        }
        let mut fences = Vec::new();
        for f in &s.fastpay_version_fences {
            let types::FastPayRecoveryDecisionV1::Confirmed {
                order_digest,
                certificate_digest,
            } = &f.decision
            else {
                panic!("unexpected cancellation")
            };
            let n = self.identify(
                f.certificate.as_ref().unwrap(),
                &f.lock_id,
                order_digest,
                certificate_digest,
            );
            let order = &self.certs[&n].order;
            assert_eq!(f.schema, types::FASTPAY_VERSION_FENCE_SCHEMA_V1);
            assert_eq!(f.operation, types::FastPayOperationKindV1::Transfer);
            assert_eq!(f.registry_root, order.domain.registry_id);
            assert_eq!(f.committee_epoch, order.recovery.committee_epoch);
            assert_eq!(f.inputs, order.inputs);
            let mut next = order.inputs.clone();
            next[0].version += 1;
            assert_eq!(f.next_versions, next);
            let origin = match f.origin {
                Origin::Consensusless => "D",
                Origin::OrderedRecovery => "R",
            };
            fences.push(format!("{n}{origin}@{}", f.decided_at_height));
        }
        let floor = s
            .fastpay_mint_version
            .map_or_else(|| "-".into(), |x| x.to_string());
        // The Lean ghost burn counter includes direct and historical payments,
        // even when legacy receipts report zero. Compare receipt fees separately.
        format!(
            "1:{}/{objects}/{}/{}/{floor}/{}",
            account.balance,
            reveals.join(","),
            fences.join(","),
            600 - live
        )
    }
}

#[derive(Clone, Copy)]
enum Action {
    File(u64),
    Decide(u64),
    Direct(u64),
    Begin(&'static [u64]),
    Finish(&'static [u64]),
    Wrap(u64),
}

fn export(fixture: &Fixture, activation: u64) -> Vec<String> {
    use Action::*;
    let actions = [
        (119, File(1)),
        (119, File(2)),
        (120, Begin(&[])),
        (120, Decide(1)),
        (120, Decide(1)),
        (120, File(4)),
        (121, Direct(3)),
        (121, Begin(&[3])),
        (121, File(4)),
        (121, File(4)),
        (121, Decide(4)),
        (121, Finish(&[3])),
        (122, Begin(&[])),
        (122, File(4)),
        (130, Decide(2)),
        (130, Finish(&[])),
        (131, Begin(&[])),
        (131, Wrap(4)),
        (131, File(4)),
        (1_000_000, File(5)),
    ];
    let rules = AssetExecutionCompatibility::strict()
        .with_fastpay_recovery_v2_activation_height(Some(1))
        .with_fastpay_redemption_v1_activation_height(Some(activation));
    let mut s = fixture.initial.clone();
    let mut rows = Vec::new();
    for (h, action) in actions {
        let before = fixture.state(&s);
        let (label, result) = match action {
            File(n) | Decide(n) => {
                let c = &fixture.certs[&n];
                let (label, operation) = if matches!(action, File(_)) {
                    (
                        format!("file {n}"),
                        Op::FastPayRecoveryReveal {
                            certificate: Certificate::Transfer(c.clone()),
                        },
                    )
                } else {
                    (
                        format!("decide {n}"),
                        Op::FastPayRecoveryDecision {
                            request: types::FastPayRecoveryDecisionRequestV1 {
                                schema: types::FASTPAY_RECOVERY_DECISION_REQUEST_SCHEMA_V1.into(),
                                submitted_at_height: h,
                                cancel_attestations: vec![],
                                signed_order: types::FastPaySignedOrderV1::Transfer(
                                    types::SignedOwnedTransferOrderV3 {
                                        order: c.order.clone(),
                                        owner_pubkey_hex: c.owner_pubkey_hex.clone(),
                                        owner_signature_hex: c.owner_signature_hex.clone(),
                                    },
                                ),
                            },
                        },
                    )
                };
                let old = s.clone();
                let receipt = execute_fastlane_primary_transaction_with_compatibility(
                    &mut s,
                    &types::FastLanePrimaryTransactionV1 { operation },
                    h,
                    rules,
                );
                assert_eq!(
                    receipt.accepted,
                    !receipt.code.ends_with("_rejected"),
                    "{receipt:?}"
                );
                if !receipt.accepted {
                    assert_eq!(s, old);
                }
                (
                    label,
                    format!(
                        "{}:{}:{}",
                        receipt.code, receipt.fee_charged, receipt.fee_burned
                    ),
                )
            }
            Direct(n) => {
                let cm = &fixture.initial.fastpay_recovery_committees[0];
                let ctx = FastPayRecoveryVerificationContext {
                    validator_public_keys: &cm.validator_public_keys(),
                    expected_domain: &cm.certificate_domain(),
                    committee_epoch: cm.committee_epoch,
                    policy: fixture.initial.fastpay_recovery_policy.as_ref().unwrap(),
                    quorum: cm.quorum,
                    strict_votes: false,
                    profile_rules: types::FastPayProfileRules::LEGACY,
                };
                execution::apply_owned_transfer_certificate_v3(&mut s, &fixture.certs[&n], ctx, h)
                    .unwrap();
                (format!("direct {n}"), "applied".into())
            }
            Begin(ns) | Finish(ns) => {
                let effects = ns
                    .iter()
                    .map(|n| {
                        s.fastpay_version_fences
                            .iter()
                            .find(|f| f.lock_id == fixture.certs[n].order.recovery.lock_id)
                            .unwrap()
                            .clone()
                    })
                    .collect::<Vec<_>>();
                let permanent = rules.fastpay_redemption_v1_active(h);
                let start = Some(if permanent { activation } else { 121 });
                if matches!(action, Begin(_)) {
                    execution::begin_fastpay_pruning_block_with_redemption(
                        &mut s, start, h, &effects, permanent,
                    );
                    (format!("begin {ns:?}"), "ok".into())
                } else {
                    execution::prune_finalized_fastpay_records(&mut s, start, h, &effects);
                    (format!("finish {ns:?}"), "ok".into())
                }
            }
            Wrap(n) => {
                execution::wrap_to_owned(
                    &mut s,
                    "alice",
                    fixture.alice.clone(),
                    100,
                    "PFT".into(),
                    format!("input-{n}"),
                )
                .unwrap();
                (format!("wrap {n}"), "minted".into())
            }
        };
        rows.push(format!(
            "{before}|{activation} {h} {label}|{result}|{}",
            fixture.state(&s)
        ));
    }
    rows
}

#[test]
fn rust_trace_matches_lean_and_mutations_are_rejected() {
    let fixture = Fixture::new();
    let rows = [120, 121, 122]
        .into_iter()
        .flat_map(|a| export(&fixture, a))
        .collect::<Vec<_>>();
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/lean/fastpay-v3");
    let build = Command::new("lake")
        .current_dir(&package)
        .args(["build", "--wfail", "fastpay_v3_check"])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let temp = tempfile::tempdir().unwrap();
    let trace = temp.path().join("fastpay.trace");
    let check = |data: &str| {
        fs::write(&trace, data).unwrap();
        Command::new(package.join(".lake/build/bin/fastpay_v3_check"))
            .arg("--trace")
            .arg(&trace)
            .output()
            .unwrap()
    };
    let actual = rows.join("\n") + "\n";
    if let Some(path) = std::env::var_os("FASTPAY_V3_TRACE") {
        fs::write(path, &actual).unwrap();
    }
    let result = check(&actual);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        format!("matched {} transitions", rows.len())
    );
    for (label, from, to) in [
        ("|121 120 file 4|", "reveal_rejected:0:0", "confirmed:1:1"),
        ("|121 121 begin [3]|", "/3D@110/8/", "//8/"),
        ("|121 121 file 4|", "14.8:2:99:0", "14.8:2:100:0"),
        ("|121 131 wrap 4|", "4.8:1:100:0", "4.1:1:100:0"),
    ] {
        let i = rows.iter().position(|r| r.contains(label)).unwrap();
        let mut bad = rows.clone();
        let (before, after) = rows[i].split_once(label).unwrap();
        assert!(after.contains(from), "{after}");
        bad[i] = format!("{before}{label}{}", after.replacen(from, to, 1));
        let result = check(&(bad.join("\n") + "\n"));
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            !result.status.success()
                && error.contains(&format!("trace mismatch at row {}:", i + 1)),
            "{error}"
        );
    }
    println!(
        "fastpay-v3 differential oracle passed ({} transitions, 4 mutations rejected)",
        rows.len()
    );
}
