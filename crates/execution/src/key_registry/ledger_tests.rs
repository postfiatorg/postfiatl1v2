use super::ledger::{execute, verify_snapshot};
use super::*;
use crate::AssetExecutionCompatibility as Rules;
use base64::{engine::general_purpose::STANDARD, Engine};
use postfiat_crypto_provider::{
    signature::{self, SignatureKeyPair},
    TX_SIGNATURE_CONTEXT,
};
use postfiat_types::root_accounts::{everyday_context, CONSENT_CONTEXT};
use AssetTransactionOperation as Op;

fn fixture() -> (Genesis, LedgerState, Rules) {
    let mut g = Genesis::new("demo");
    g.root_account_hash = Some(ChainHash::Sha3_384);
    let mut l = LedgerState::new(vec![
        Account::new(owner().to_string(), 1_000_000, None),
        Account::new(RootAddress([3; 32]).to_string(), 200, None),
    ]);
    l.everyday_key_owners = Some(Default::default());
    let mut rules = Rules::strict()
        .with_account_profile(&g)
        .with_rejected_tx_fee_activation_height(Some(1))
        .with_fee_schedule_v1_activation_height(Some(1));
    rules.key_registry_v1 = true;
    (g, l, rules)
}
fn root() -> &'static SignatureKeyPair {
    static KEY: std::sync::OnceLock<SignatureKeyPair> = std::sync::OnceLock::new();
    KEY.get_or_init(|| signature::root_key_from_seeds(&[61; 96]))
}
fn owner() -> RootAddress {
    RootAddress::derive(
        ChainHash::Sha3_384,
        root().public_key.as_slice().try_into().unwrap(),
    )
}
fn spending(i: u8) -> SignatureKeyPair {
    signature::keygen_from_seed(EVERYDAY, &[i; 32]).unwrap()
}
fn signed(p: &mut Payment, c: &Chain, key: u8) {
    *p.signature = signature::sign_with_seed(
        EVERYDAY,
        &spending(key).private_key,
        &everyday_context(p.version),
        &p.unsigned(c).signing_bytes(),
        &[0; 32],
    )
    .unwrap()
    .try_into()
    .unwrap();
}
fn pay(c: &Chain, key: u8, version: u64, sequence: u64, amount: u64, fee: u64) -> Entry {
    let mut p = Payment {
        sender: owner(),
        version,
        recipient: RootAddress([3; 32]),
        amount,
        fee,
        sequence,
        signature: Box::new([0; 4627]),
    };
    signed(&mut p, c, key);
    Entry::Payment(p)
}
fn control(c: &Chain, sequence: u64, operation: Op) -> Entry {
    let unsigned = UnsignedAssetTransaction {
        everyday_intent: None,
        root_business: None,
        chain_id: c.name.clone(),
        genesis_hash: bytes_to_hex(&c.genesis),
        protocol_version: c.protocol,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: operation.transaction_kind().into(),
        signature_algorithm_id: ROOT.algorithm_id().into(),
        source: owner().to_string(),
        fee: 400,
        sequence,
        operation,
    };
    let sig = signature::sign(
        ROOT,
        &root().private_key,
        TX_SIGNATURE_CONTEXT,
        &unsigned.signing_bytes(),
    )
    .unwrap();
    Entry::Wrapped(Box::new(Wrapper::AssetTransactions(
        SignedAssetTransaction {
            unsigned,
            algorithm_id: ROOT.algorithm_id().into(),
            public_key_hex: bytes_to_hex(&root().public_key),
            signature_hex: bytes_to_hex(&sig),
        },
    )))
}
fn appoint(c: &Chain, version: u64, sequence: u64, key: u8) -> Entry {
    let k = spending(key);
    let mut op = EverydayKeyAppointment {
        rotation: None,
        everyday_scheme: None,
        initial_limit: None,
        account: owner().to_string(),
        epoch: version,
        everyday_public_key_base64: STANDARD.encode(&k.public_key),
        consent_signature_base64: String::new(),
    };
    op.consent_signature_base64 = STANDARD.encode(
        signature::sign(
            EVERYDAY,
            &k.private_key,
            CONSENT_CONTEXT,
            &op.consent_bytes(&c.name, &bytes_to_hex(&c.genesis), c.protocol),
        )
        .unwrap(),
    );
    control(
        c,
        sequence,
        if version == 0 {
            Op::AppointEverydayKey(op)
        } else {
            Op::ReplaceEverydayKey(op)
        },
    )
}
fn withdraw(c: &Chain, fee: u64) -> Entry {
    let mut w = Withdrawal {
        unsigned: WithdrawalFields {
            chain_id: c.name.clone(),
            genesis_hash: bytes_to_hex(&c.genesis),
            protocol_version: c.protocol,
            address_namespace: ADDRESS_NAMESPACE.into(),
            transaction_kind: WITHDRAW.into(),
            signature_algorithm_id: ROOT.algorithm_id().into(),
            source: owner().to_string(),
            fee,
            sequence: 2,
            operation: WITHDRAW.into(),
            account: owner().to_string(),
            epoch: 1,
        },
        algorithm_id: ROOT.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&root().public_key),
        signature_hex: String::new(),
    };
    w.signature_hex = bytes_to_hex(
        &signature::sign(
            ROOT,
            &root().private_key,
            TX_SIGNATURE_CONTEXT,
            &w.signing_bytes(c).unwrap(),
        )
        .unwrap(),
    );
    Entry::Withdrawal(Box::new(w))
}
fn guard(c: &Chain) -> Entry {
    control(
        c,
        2,
        Op::SetFastPayGuard(FastPayGuardEdit {
            limit: Some(5000),
            account: owner().to_string(),
            epoch: 1,
            enabled: true,
        }),
    )
}
fn active() -> (Genesis, LedgerState, Rules, Chain) {
    let (g, mut l, r) = fixture();
    let c = Chain::from_genesis(&g).unwrap();
    let receipt = execute(&g, &mut l, &[appoint(&c, 0, 1, 1)], 80, r).unwrap();
    assert!(receipt[0].accepted, "{}", receipt[0].code);
    (g, l, r, c)
}

#[test]
fn appointment_first_spend_and_replay() {
    let (g, mut live, r) = fixture();
    let c = Chain::from_genesis(&g).unwrap();
    let mut replay = live.clone();
    let entries = [pay(&c, 1, 1, 1, 1000, 40), appoint(&c, 0, 1, 1)];
    let b = encode(&entries, &c).unwrap();
    let receipts = execute(&g, &mut live, &entries, 80, r).unwrap();
    assert!(receipts.iter().all(|x| x.accepted));
    assert_eq!(receipts[0].tx_id, entries[1].id(&c).unwrap());
    let recovered = decode(&b, &c).unwrap();
    assert_eq!(
        execute(&g, &mut replay, &recovered, 80, r).unwrap(),
        receipts
    );
    assert_eq!(json(&live).unwrap(), json(&replay).unwrap());
    #[cfg(feature = "keyed-ledger")]
    assert_eq!(state_root(&live), state_root(&replay));
    assert_eq!(live.account(&owner().to_string()).unwrap().sequence, 1);
    let reused = execute(&g, &mut live, &[appoint(&c, 1, 2, 1)], 81, r).unwrap();
    assert!(!reused[0].accepted);
}

#[cfg(feature = "keyed-ledger")]
fn state_root(l: &LedgerState) -> [u8; 48] {
    postfiat_state_engine::bare_root(postfiat_types::keyed_ledger::entries(l).unwrap()).unwrap()
}

#[test]
fn withdrawal_gap_and_recovery() {
    let (g, mut l, r, c) = active();
    let id = owner().to_string();
    let w = withdraw(&c, 0);
    for expected in [true, false] {
        let rc = execute(&g, &mut l, std::slice::from_ref(&w), 90, r).unwrap();
        assert_eq!(rc[0].accepted, expected);
    }
    let a = l.account(&id).unwrap();
    assert!(a.public_key_hex.is_none());
    let auth = a.root_authority.as_ref().unwrap();
    assert_eq!(
        (auth.epoch, auth.root_sequence(), auth.free_edit),
        (1, 2, false)
    );
    assert_eq!(auth.everyday_scheme, EVERYDAY.algorithm_id());
    let mut edit = guard(&c);
    if let Entry::Wrapped(w) = &mut edit {
        if let Wrapper::AssetTransactions(t) = w.as_mut() {
            t.unsigned.sequence = 3;
            t.signature_hex = bytes_to_hex(
                &signature::sign(
                    ROOT,
                    &root().private_key,
                    TX_SIGNATURE_CONTEXT,
                    &t.unsigned.signing_bytes(),
                )
                .unwrap(),
            );
        }
    }
    assert!(!execute(&g, &mut l, &[edit], 91, r).unwrap()[0].accepted);
    let mut restored: LedgerState = serde_json::from_slice(&json(&l).unwrap()).unwrap();
    verify_snapshot(&restored, c.hash, 91).unwrap();
    let result = execute(
        &g,
        &mut restored,
        &[pay(&c, 2, 2, 1, 100, 40), appoint(&c, 1, 3, 2)],
        95,
        r,
    )
    .unwrap();
    assert!(result.iter().all(|x| x.accepted));
    let a = restored
        .account(&id)
        .unwrap()
        .root_authority
        .as_ref()
        .unwrap();
    assert_eq!(a.epochs[0].superseded_at_height, Some(90));
    assert_eq!(a.epochs[1].active_from_height, 95);
    assert_eq!(a.root_sequence(), 3);
    let mut lost = restored.clone();
    lost.everyday_key_owners.as_mut().unwrap().clear();
    assert!(verify_snapshot(&lost, c.hash, 95).is_err());
    let (_, mut recovered, _) = fixture();
    crate::root_accounts::bind_recovered_account(
        recovered.account_mut(&id).unwrap(),
        &bytes_to_hex(&root().public_key),
        75,
    );
    verify_snapshot(&recovered, c.hash, 95).unwrap();
    assert!(execute(&g, &mut recovered, &[appoint(&c, 1, 2, 2)], 96, r).unwrap()[0].accepted);
}

fn permutations<T>(items: &mut [T], at: usize, check: &mut impl FnMut(&[T])) {
    if at == items.len() {
        check(items);
        return;
    }
    for i in at..items.len() {
        items.swap(at, i);
        permutations(items, at + 1, check);
        items.swap(at, i);
    }
}

#[test]
fn protection_priority_and_atomic_rollback() {
    let (g, l, r, c) = active();
    crate::with_genesis_hash_memo(&g, || {
        let old = pay(&c, 1, 1, 1, 100, 40);
        let new = pay(&c, 2, 2, 1, 100, 40);
        let replace = appoint(&c, 1, 2, 2);
        let guard = guard(&c);
        let stop = withdraw(&c, 300);
        let mut all = [
            replace.clone(),
            guard.clone(),
            stop.clone(),
            old.clone(),
            new.clone(),
        ];
        let mut n = 0;
        permutations(&mut all, 0, &mut |entries| {
            let mut state = l.clone();
            assert!(execute(&g, &mut state, entries, 90, r).is_err());
            assert_eq!(state, l);
            n += 1;
        });
        assert_eq!(n, 120);
        for (edit, key) in [(replace, 2), (guard, 1)] {
            let valid = pay(&c, key, 2, 1, 100, 40);
            for mut pair in [[old.clone(), edit.clone()], [valid, edit.clone()]] {
                let expected = pair[0].id(&c).unwrap() != old.id(&c).unwrap();
                permutations(&mut pair, 0, &mut |entries| {
                    let mut state = l.clone();
                    let rc = execute(&g, &mut state, entries, 90, r);
                    assert_eq!(rc.is_ok(), expected);
                    if let Ok(rows) = rc {
                        assert!(rows.iter().all(|x| x.accepted))
                    }
                });
            }
        }
        for entry in [old, new] {
            permutations(&mut [entry, stop.clone()], 0, &mut |entries| {
                assert!(execute(&g, &mut l.clone(), entries, 90, r).is_err());
            });
        }
    });
}

#[test]
fn fees_signatures_and_disabled_switch() {
    let (g, l, r, c) = active();
    let a = owner().to_string();
    let mut off = r;
    off.key_registry_v1 = false;
    let mut scratch = l.clone();
    for entry in [pay(&c, 1, 1, 1, 1, 40), withdraw(&c, 300)] {
        assert!(execute(&g, &mut scratch, &[entry], 90, off).is_err());
    }
    assert_eq!(scratch, l);
    for (amount, fee, seq) in [(0, 40, 1), (1, 39, 1), (1, 40, 2), (1, 999_600, 1)] {
        let mut state = l.clone();
        assert!(execute(&g, &mut state, &[pay(&c, 1, 1, seq, amount, fee)], 90, r).is_err());
        assert_eq!(state, l);
    }
    let wrong = pay(&c, 2, 1, 2, 1, 39);
    assert_eq!(
        execute(&g, &mut scratch, &[wrong], 90, r).unwrap_err(),
        "bad signature"
    );
    let fails = pay(&c, 1, 1, 1, 999_552, 40);
    assert!(execute(
        &g,
        &mut scratch,
        std::slice::from_ref(&fails),
        90,
        r.with_rejected_tx_fee_activation_height(None)
    )
    .is_err());
    let rc = execute(&g, &mut scratch, &[fails], 90, r).unwrap();
    assert!(!rc[0].accepted);
    assert_eq!(rc[0].fee_burned, 40);
    assert_eq!(scratch.account(&a).unwrap().balance, 999_560);
    assert_eq!(scratch.account(&a).unwrap().sequence, 1);
    let mut state = l.clone();
    let guard = guard(&c);
    assert!(execute(&g, &mut state, &[guard, pay(&c, 1, 2, 1, 5001, 40)], 90, r).is_err());
    assert_eq!(state, l);
}

/// CPU only, no disk or network in the measured loop. Run the compiled
/// test binary alone on Linux. Read the scheduler's per-thread runtime.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "manual processor comparison"]
fn read_and_check_cpu() {
    use std::hint::black_box;
    fn cpu() -> u64 {
        let t = rustix::time::clock_gettime(rustix::time::ClockId::ThreadCPUTime);
        t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
    }
    const N: u64 = 1000;
    fn measure<R>(f: impl Fn() -> R) -> u64 {
        for _ in 0..20 {
            black_box(f());
        }
        let start = cpu();
        for _ in 0..N {
            black_box(f());
        }
        cpu() - start
    }
    let v: serde_json::Value = serde_json::from_str(include_str!("key_registry_v1.json")).unwrap();
    let x = &v["single"]["entries"][0];
    let b = hex_to_bytes(x["frame_hex"].as_str().unwrap()).unwrap();
    let old = x["canonical_json"].as_str().unwrap().as_bytes();
    let c = Chain {
        name: "demo".into(),
        genesis: [0; 48],
        protocol: 2,
        hash: ChainHash::Sha3_384,
    };
    let read_json = || serde_json::from_slice::<SignedTransfer>(black_box(old)).unwrap();
    let read_frame = || Payment::decode(black_box(&b)).unwrap();
    let t = read_json();
    let p = read_frame();
    let mut g = Genesis::new("demo");
    g.root_account_hash = Some(c.hash);
    let mut a = Account::new(&t.unsigned.from, 10000, Some(t.public_key_hex.clone()));
    let mut rows = Vec::new();
    for epoch in 1..=3 {
        rows.push(postfiat_types::root_accounts::EverydayEpoch {
            rotated_root: None,
            epoch,
            everyday_scheme: EVERYDAY.algorithm_id().into(),
            public_key_hex: if epoch == 3 {
                t.public_key_hex.clone()
            } else {
                bytes_to_hex(&spending(epoch as u8).public_key)
            },
            guard: false,
            active_from_height: epoch,
            superseded_at_height: (epoch < 3).then_some(epoch + 1),
        });
    }
    a.root_authority = Some(RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        free_edit: true,
        protection_fees: 0,
        root_public_key_hex: "11".repeat(64),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 3,
        epochs: rows,
    });
    let l = LedgerState::new(vec![a]);
    let old_check = |t: &SignedTransfer| {
        assert!(crate::verify_account_signature(
            &g,
            &l,
            &t.unsigned.from,
            EVERYDAY,
            &hex_to_bytes(&t.public_key_hex).unwrap(),
            &t.unsigned.signing_bytes(),
            &hex_to_bytes(&t.signature_hex).unwrap(),
            Some(90)
        )
        .is_ok());
    };
    let new_check = |p: &Payment| {
        black_box(p.authenticate(&c, &l, 90).unwrap());
    };
    for round in 0..5 {
        for new in [round % 2 == 1, round % 2 == 0] {
            let (name, read, check, total) = if new {
                (
                    "frame",
                    measure(read_frame),
                    measure(|| new_check(&p)),
                    measure(|| new_check(&read_frame())),
                )
            } else {
                (
                    "json",
                    measure(read_json),
                    measure(|| old_check(&t)),
                    measure(|| old_check(&read_json())),
                )
            };
            println!(
                "cpu_ns {round} {name} {N} {read} {check} {total} load {}",
                std::fs::read_to_string("/proc/loadavg").unwrap().trim()
            );
        }
    }
}

#[test]
fn admission_after_edits_and_control_refusals() {
    let (g, mut l, r, c) = active();
    let entry = pay(&c, 1, 1, 1, 200, 40);
    let Entry::Payment(p) = &entry else { panic!() };
    let pk = spending(1);
    let mut old = p
        .expand(&c, pk.public_key.as_slice().try_into().unwrap())
        .unwrap();
    old.unsigned.everyday_intent = None;
    assert_eq!(&Payment::from_wallet(&old, &c, &l, 90).unwrap(), p);
    let mut bad = old.clone();
    bad.unsigned.amount += 1;
    assert_eq!(Payment::from_wallet(&bad, &c, &l, 90), Err("bad signature"));
    let stop = withdraw(&c, 300);
    for i in 0..4 {
        let mut w = stop.clone();
        let Entry::Withdrawal(ref mut control) = w else {
            panic!()
        };
        match i {
            0 => control.unsigned.chain_id.push('x'),
            1 => control.unsigned.epoch = 0,
            2 => control.public_key_hex = "13".repeat(64),
            _ => control.unsigned.sequence = 1,
        }
        let binary = encode(&[entry.clone(), w], &c).unwrap();
        let parsed = decode(&binary, &c).unwrap();
        let mut scratch = l.clone();
        let receipts = execute(&g, &mut scratch, &parsed, 90, r).unwrap();
        assert!(!receipts[0].accepted && receipts[1].accepted);
        assert_eq!(receipts[0].fee_burned, 0);
        assert_eq!(
            scratch
                .account(&owner().to_string())
                .unwrap()
                .root_authority
                .as_ref()
                .unwrap()
                .root_sequence(),
            1
        );
    }
    let mut missing = l.clone();
    missing
        .account_mut(&owner().to_string())
        .unwrap()
        .root_authority = None;
    assert!(Payment::from_wallet(&old, &c, &missing, 90).is_err());
    let id = owner().to_string();
    l.account_mut(&id)
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap()
        .protection_fees = 200;
    let before = l.account(&id).unwrap().balance;
    assert!(execute(&g, &mut l, &[stop], 90, r).unwrap()[0].accepted);
    let a = l.account(&id).unwrap();
    assert_eq!(a.balance, before - 100);
    assert!(a.root_authority.as_ref().unwrap().free_edit);
    assert_eq!(
        Payment::from_wallet(&old, &c, &l, 91),
        Err("closed or wrong key")
    );
}

#[test]
fn snapshot_rejects_orphan_stale_and_missing_history() {
    let (g, mut l, r, c) = active();
    let id = owner().to_string();
    let key = postfiat_types::root_accounts::everyday_key_fingerprint(&spending(1).public_key);
    assert!(execute(&g, &mut l, &[guard(&c)], 90, r).unwrap()[0].accepted);
    let mut bad = l.clone();
    bad.everyday_key_owners
        .as_mut()
        .unwrap()
        .get_mut(&key)
        .unwrap()
        .epoch = 1;
    assert!(verify_snapshot(&bad, c.hash, 90).is_err());
    let mut bad = l.clone();
    bad.account_mut(&id)
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap()
        .epochs
        .remove(0);
    assert!(verify_snapshot(&bad, c.hash, 90).is_err());
    l.everyday_key_owners.as_mut().unwrap().insert(
        "00".repeat(48),
        postfiat_types::root_accounts::KeyAppointment {
            owner: id,
            epoch: 2,
        },
    );
    assert!(verify_snapshot(&l, c.hash, 90).is_err());
}

#[test]
fn invalid_consent_and_two_consecutive_new_payments() {
    let (g, mut l, r, c) = active();
    let next = appoint(&c, 1, 2, 2);
    let Entry::Wrapped(w) = &next else { panic!() };
    let Wrapper::AssetTransactions(tx) = w.as_ref() else {
        panic!()
    };
    let mut op = tx.unsigned.operation.clone();
    let Op::ReplaceEverydayKey(ref mut replacement) = op else {
        panic!()
    };
    replacement.consent_signature_base64 = STANDARD.encode([0; 4627]);
    let wrong = control(&c, 2, op);
    let before = l.clone();
    let result = execute(&g, &mut l, &[wrong], 90, r).unwrap();
    assert!(!result[0].accepted);
    assert_eq!(before, l);
    let entries = [pay(&c, 2, 2, 1, 100, 40), next, pay(&c, 2, 2, 2, 200, 40)];
    let wire = encode(&entries, &c).unwrap();
    let (commit, decoded) = Commitment::checked(&wire, &c).unwrap();
    let reference = (&*commit.batch_id, &*commit.payload_hash, 3);
    assert!(
        batch::checked_binary(&wire, &c, reference, wire.len(), 130, |_| Err("unknown")).is_err()
    );
    assert!(
        batch::checked_binary(&wire, &c, reference, wire.len(), 131, |_| Err("unknown")).is_ok()
    );
    let rc = execute(&g, &mut l, &decoded, 90, r).unwrap();
    assert!(rc.iter().all(|row| row.accepted));
    assert_eq!(l.account(&owner().to_string()).unwrap().sequence, 2);
    let mut replay: LedgerState = serde_json::from_slice(&json(&before).unwrap()).unwrap();
    assert_eq!(rc, execute(&g, &mut replay, &entries, 90, r).unwrap());
    assert_eq!(l, replay);
}

#[test]
fn genesis_root_without_appointment() {
    let (g, mut l, r) = fixture();
    let c = Chain::from_genesis(&g).unwrap();
    let address = owner().to_string();
    // Same shape as the genesis faucet produced by root_faucet_account.
    l.account_mut(&address).unwrap().root_authority = Some(RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        epochs: Vec::new(),
        free_edit: false,
        protection_fees: 0,
        root_public_key_hex: bytes_to_hex(&root().public_key),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 0,
    });
    verify_snapshot(&l, c.hash, 0).unwrap();
    let mut corrupt = l.clone();
    corrupt.account_mut(&address).unwrap().public_key_hex =
        Some(bytes_to_hex(&spending(1).public_key));
    assert!(verify_snapshot(&corrupt, c.hash, 0).is_err());
    let mut stop = withdraw(&c, 300);
    if let Entry::Withdrawal(w) = &mut stop {
        w.unsigned.epoch = 0;
        w.unsigned.sequence = 1;
        w.signature_hex = bytes_to_hex(
            &signature::sign(
                ROOT,
                &root().private_key,
                TX_SIGNATURE_CONTEXT,
                &w.signing_bytes(&c).unwrap(),
            )
            .unwrap(),
        );
    }
    let before = l.clone();
    let rc = execute(&g, &mut l, &[stop], 1, r).unwrap();
    assert!(!rc[0].accepted);
    assert_eq!(rc[0].fee_burned, 0);
    assert_eq!(l, before);
    let entries = [pay(&c, 1, 1, 1, 100, 40), appoint(&c, 0, 1, 1)];
    let rc = execute(&g, &mut l, &entries, 2, r).unwrap();
    assert!(rc.iter().all(|row| row.accepted));
    verify_snapshot(&l, c.hash, 2).unwrap();
}

fn ordinary_control(g: &Genesis, l: &mut LedgerState, e: &Entry, h: u64) -> Receipt {
    let Entry::Wrapped(w) = e else { panic!() };
    let Wrapper::AssetTransactions(t) = w.as_ref() else {
        panic!()
    };
    let off = Rules::strict()
        .with_account_profile(g)
        .with_fee_schedule_v1_activation_height(Some(1));
    assert!(!off.key_registry_v1);
    crate::execute_asset_transaction_with_compatibility(g, l, t, h, off)
}

#[test]
fn resume_through_ordinary_execution_after_switch_off() {
    let (g, mut ledger, on, c) = active();
    let address = owner().to_string();
    let mut never_on = ledger.clone();
    let before = json(&never_on).unwrap();
    let stale = appoint(&c, 1, 3, 2);
    let reject = ordinary_control(&g, &mut never_on, &stale, 90);
    assert_eq!(reject.code, "bad_key_epoch");
    assert_eq!(json(&never_on).unwrap(), before);
    let replace = appoint(&c, 1, 2, 2);
    let mut reference = ledger.clone();
    let expected = execute(&g, &mut reference, std::slice::from_ref(&replace), 90, on).unwrap();
    assert_eq!(
        ordinary_control(&g, &mut never_on, &replace, 90),
        expected[0]
    );
    assert_eq!(json(&never_on).unwrap(), json(&reference).unwrap());
    let stop = withdraw(&c, 300);
    assert!(execute(&g, &mut ledger, &[stop], 90, on).unwrap()[0].accepted);
    let resumed = ordinary_control(&g, &mut ledger, &stale, 95);
    assert!(resumed.accepted, "{}", resumed.code);
    let a = ledger
        .account(&address)
        .unwrap()
        .root_authority
        .as_ref()
        .unwrap();
    assert_eq!(a.epochs[0].superseded_at_height, Some(90));
    assert_eq!(a.epochs[1].active_from_height, 95);
    assert_eq!(a.root_sequence(), 3);
    verify_snapshot(&ledger, c.hash, 95).unwrap();
}

#[test]
fn shared_guard_classification_preserves_existing_priority() {
    let (_, mut ledger, _, c) = active();
    let Entry::Wrapped(edit) = guard(&c) else {
        panic!()
    };
    let input = crate::TransparentInput::from(edit.as_ref());
    assert_eq!(input.phase(&ledger), 0);
    let a = ledger
        .account_mut(&owner().to_string())
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap();
    a.epochs.last_mut().unwrap().guard = true;
    assert_eq!(a.spending.limit, None);
    // Main does not count None -> Some on an already enabled guard as prepaid.
    assert_eq!(input.phase(&ledger), 1);
    ledger
        .account_mut(&owner().to_string())
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap()
        .spending
        .limit = Some(6000);
    assert_eq!(input.phase(&ledger), 0);
}

#[cfg(feature = "keyed-ledger")]
#[test]
fn keyed_snapshot_round_trips_each_authority_shape() {
    use postfiat_types::keyed_ledger::{decode, entries};
    fn restore(state: &LedgerState, height: u64) -> LedgerState {
        let rows = entries(state).unwrap();
        let expected = postfiat_state_engine::bare_root(&rows).unwrap();
        let restored = decode(&rows).unwrap();
        verify_snapshot(&restored, ChainHash::Sha3_384, height).unwrap();
        assert_eq!(entries(&restored).unwrap(), rows);
        assert_eq!(state_root(&restored), expected);
        assert_eq!(&restored, state);
        restored
    }
    let (g, mut live, r, c) = active();
    // Keyed decoding restores accounts in address order.
    live.accounts.sort_by_key(|a| a.address.clone());
    let _active = restore(&live, 80);
    assert!(execute(&g, &mut live, &[withdraw(&c, 300)], 90, r).unwrap()[0].accepted);
    let mut joined = restore(&live, 90);
    let edits = [appoint(&c, 1, 3, 2), pay(&c, 2, 2, 1, 100, 40)];
    let applied = execute(&g, &mut live, &edits, 95, r).unwrap();
    assert!(applied.iter().all(|x| x.accepted));
    assert_eq!(execute(&g, &mut joined, &edits, 95, r).unwrap(), applied);
    assert_eq!(restore(&joined, 95), live);
    let (_, mut recovered, _) = fixture();
    recovered.accounts.sort_by_key(|a| a.address.clone());
    crate::root_accounts::bind_recovered_account(
        recovered.account_mut(&owner().to_string()).unwrap(),
        &bytes_to_hex(&root().public_key),
        80,
    );
    let mut recovered = restore(&recovered, 80);
    assert!(execute(&g, &mut recovered, &[appoint(&c, 1, 2, 3)], 90, r).unwrap()[0].accepted);
    restore(&recovered, 90);
}

fn wrapped_old_payment(c: &Chain) -> Entry {
    let unsigned = UnsignedPaymentV2 {
        everyday_intent: Some(EverydayIntent::default()),
        chain_id: c.name.clone(),
        genesis_hash: bytes_to_hex(&c.genesis),
        protocol_version: c.protocol,
        address_namespace: ADDRESS_NAMESPACE.into(),
        transaction_kind: PAYMENT_V2_TRANSACTION_KIND.into(),
        signature_algorithm_id: EVERYDAY.algorithm_id().into(),
        from: owner().to_string(),
        to: RootAddress([3; 32]).to_string(),
        amount: 100,
        fee: 100,
        sequence: 1,
        memos: Vec::new(),
    };
    let k = spending(1);
    let sig = signature::sign(
        EVERYDAY,
        &k.private_key,
        &everyday_context(1),
        &unsigned.signing_bytes(),
    )
    .unwrap();
    Entry::Wrapped(Box::new(Wrapper::PaymentsV2(SignedPaymentV2 {
        unsigned,
        algorithm_id: EVERYDAY.algorithm_id().into(),
        public_key_hex: bytes_to_hex(&k.public_key),
        signature_hex: bytes_to_hex(&sig),
    })))
}

#[test]
fn ordered_controls_with_late_guard_and_old_wrapped_payment() {
    let (g, mut parent, r, c) = active();
    let address = owner().to_string();
    let a = parent
        .account_mut(&address)
        .unwrap()
        .root_authority
        .as_mut()
        .unwrap();
    a.epochs.last_mut().unwrap().guard = true;
    assert_eq!(a.spending.limit, None);
    let old = wrapped_old_payment(&c);
    assert!(
        execute(&g, &mut parent.clone(), std::slice::from_ref(&old), 89, r).unwrap()[0].accepted
    );
    let mut inputs = [
        withdraw(&c, 300),
        appoint(&c, 1, 3, 2),
        control(
            &c,
            4,
            Op::SetFastPayGuard(FastPayGuardEdit {
                account: address.clone(),
                epoch: 2,
                enabled: true,
                limit: Some(5000),
            }),
        ),
        old,
        pay(&c, 2, 3, 1, 100, 40),
    ];
    let ids = inputs.each_ref().map(|e| e.id(&c).unwrap());
    let mut successes = 0;
    let mut rollbacks = 0;
    crate::with_genesis_hash_memo(&g, || {
        permutations(&mut inputs, 0, &mut |order| {
            let mut state = parent.clone();
            let ordered: Vec<_> = order.iter().map(|e| e.id(&c).unwrap()).collect();
            let position = |i: usize| ordered.iter().position(|id| *id == ids[i]).unwrap();
            let result = execute(&g, &mut state, order, 90, r);
            // Withdrawal and replacement retain their relative order in phase 0.
            if position(1) < position(0) {
                assert!(result.is_err());
                assert_eq!(state, parent);
                rollbacks += 1;
                return;
            }
            let receipts = result.unwrap();
            assert_eq!(receipts.len(), ids.len());
            let mut expected = ids.clone();
            if position(4) < position(3) {
                expected.swap(3, 4)
            }
            for (receipt, id) in receipts.iter().zip(&expected) {
                assert_eq!(&receipt.tx_id, id);
                if id == &ids[3] {
                    assert_eq!(receipt.code, "sender_mismatch");
                    assert_eq!(receipt.fee_burned, 0);
                } else {
                    assert!(receipt.accepted, "{}", receipt.code)
                }
            }
            let account = state.account(&address).unwrap();
            let auth = account.root_authority.as_ref().unwrap();
            assert_eq!(
                (account.sequence, auth.root_sequence(), auth.epoch),
                (1, 4, 3)
            );
            assert_eq!(auth.spending.limit, Some(5000));
            assert_eq!(
                state
                    .account(&RootAddress([3; 32]).to_string())
                    .unwrap()
                    .balance,
                300
            );
            successes += 1;
        });
    });
    assert_eq!((successes, rollbacks), (60, 60));
}
