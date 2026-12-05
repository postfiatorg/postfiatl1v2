#![cfg(feature = "new-devnet-accounts")]
use postfiat_crypto_provider::signature::{keygen_from_seed, SignatureKeyPair};
use postfiat_execution::root_accounts::{AccountBlock, BlockWindow, Prices, WorkBudget};
use postfiat_rpc_sdk::root_accounts::{sign_control, RootBackup};
use postfiat_types::root_accounts::{
    sign, Account, ChainHash, Domain, Envelope, Intent, Operation, RootAddress, EVERYDAY, ROOT,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::OnceLock,
};
type Rows = BTreeMap<RootAddress, Account>;

#[test]
fn spec_address_vectors_and_strict_text() {
    let pk = std::array::from_fn(|i| i as u8);
    for (hash, display) in [
        (
            ChainHash::Sha3_384,
            "pff54F911E2b54A71D9B15DFB45D82BEDEBad415dC727c3A9905C7bB36982E75D8",
        ),
        (
            ChainHash::Sha384,
            "pf3a0038e4445346Bc99542119ceA6F02958d59B39B139a444C6F361CC71CEDADC",
        ),
    ] {
        let id = RootAddress::derive(hash, &pk);
        assert_eq!(id.checksummed(), display);
        for valid in [display.to_string(), display.to_lowercase()] {
            assert_eq!(valid.parse(), Ok(id))
        }
        for bad in [
            display.to_uppercase(),
            format!(" {display}"),
            format!("{display}0"),
            display.replacen('F', "f", 1),
        ] {
            assert!(bad.parse::<RootAddress>().is_err())
        }
    }
}

struct Wallet {
    domain: Domain,
    backup: RootBackup,
    key: SignatureKeyPair,
    appointment: Vec<u8>,
    replacement: Vec<u8>,
}
fn wallet() -> &'static Wallet {
    static WALLET: OnceLock<Wallet> = OnceLock::new();
    WALLET.get_or_init(|| {
        let domain = Domain {
            chain_id: "pftl-test-1".into(),
            chain_hash: ChainHash::Sha3_384,
            genesis: [42; 48],
            protocol_version: 2,
        };
        let backup = RootBackup::from_entropy(&domain, &std::array::from_fn(|i| i as u8)).unwrap();
        let key = keygen_from_seed(EVERYDAY, &[7; 32]).unwrap();
        let appointment = sign_control(
            &backup,
            &domain,
            Operation::Appoint(key.public_key.clone()),
            1,
            0,
            80,
        )
        .unwrap();
        let next = keygen_from_seed(EVERYDAY, &[8; 32]).unwrap();
        let replacement = sign_control(
            &backup,
            &domain,
            Operation::Replace(next.public_key),
            2,
            1,
            0,
        )
        .unwrap();
        Wallet {
            domain,
            backup,
            key,
            appointment,
            replacement,
        }
    })
}
impl Wallet {
    fn id(&self) -> RootAddress {
        self.backup.address
    }
    fn block(&self) -> AccountBlock<'_> {
        AccountBlock {
            domain: &self.domain,
            prices: Prices {
                root_verify_fee: 10,
                everyday_verify_fee: 4,
                bind_expansion: 6,
                creation_expansion: 5,
                reserve: 10,
                max_transaction_bytes: 33000,
            },
            budget: WorkBudget {
                bytes: 200000,
                root_verifications: 3,
                everyday_verifications: 10,
            },
            window: BlockWindow {
                height: 1,
                length: 100,
            },
        }
    }
    fn unbound(&self) -> Rows {
        Rows::from([(self.id(), Account::funded(180))])
    }
    fn bound(&self) -> Rows {
        let mut rows = self.unbound();
        self.block()
            .apply_row_transaction(&mut rows, &self.appointment)
            .unwrap();
        rows
    }
    fn business(&self, tag: u8, fields: Vec<u8>, sequence: u64) -> Vec<u8> {
        sign(
            &self.domain,
            Intent {
                sender: self.id(),
                sequence,
                epoch: 1,
                fee: 24,
            },
            &Operation::Business { tag, fields },
            &self.key,
        )
        .unwrap()
    }
}
fn native_fields() -> Vec<u8> {
    [&[9u8; 32][..], &10u64.to_be_bytes()].concat()
}
fn memo_payment_fields() -> Vec<u8> {
    // One memo with empty type/format and one data byte.
    [
        native_fields().as_slice(),
        &[1],
        &[0; 8],
        &1u32.to_be_bytes(),
        b"x",
    ]
    .concat()
}

#[test]
fn funded_row_binds_only_on_success_and_charges_exact_work() {
    let w = wallet();
    let mut rows = w.unbound();
    let mut block = w.block();
    let initial = block.budget;
    assert_eq!(w.appointment.len(), 32649);
    let mut bad = w.appointment.clone();
    let last_sig_byte = bad.len() - 2;
    bad[last_sig_byte] ^= 1;
    for (weight, free_work, balance, expected) in [
        (11, 1, 180, "insufficient fee"),
        (10, 0, 180, "verification budget exhausted"),
        (10, 1, 89, "insufficient spendable balance"),
        (10, 1, 180, "invalid account signature"),
    ] {
        block.prices.root_verify_fee = weight;
        block.budget.root_verifications = free_work;
        rows.insert(w.id(), Account::funded(balance));
        let before = (rows.clone(), block.budget);
        assert_eq!(block.apply_row_transaction(&mut rows, &bad), Err(expected));
        assert_eq!((rows.clone(), block.budget), before);
    }
    block.budget = initial;
    let receipt = block
        .apply_row_transaction(&mut rows, &w.appointment)
        .unwrap();
    assert_eq!(
        (
            receipt.minimum_fee,
            receipt.fee_burned,
            receipt.signed_bytes,
            receipt.scheme
        ),
        (80, 80, 32649, ROOT)
    );
    assert_eq!(block.budget.bytes, initial.bytes - 32649);
    assert_eq!(
        block.budget.root_verifications,
        initial.root_verifications - 1
    );
    let row = &rows[&w.id()];
    assert_eq!(
        (row.balance, row.root_seq, row.key_epoch, row.spend_seq),
        (100, 1, 1, 0)
    );
    assert_eq!(row.everyday_key(), Some(w.key.public_key.as_slice()));
    assert_eq!(Account::decode(&row.encode().unwrap()).unwrap(), *row);
    let before = rows.clone();
    assert!(block
        .apply_row_transaction(&mut rows, &w.appointment)
        .is_err());
    assert_eq!(rows, before);
}

#[test]
fn exact_frame_lengths_and_witness_count_precede_crypto() {
    let w = wallet();
    let bytes = &w.appointment;
    let n = u32::from_be_bytes(bytes[1..5].try_into().unwrap()) as usize;
    let auth = 5 + n;
    let pk = auth + 4 + ROOT.algorithm_id().len();
    let sig = pk + 4 + ROOT.public_key_len();
    for offset in [1, auth, pk, sig, auth - 1 - EVERYDAY.public_key_len() - 4] {
        let mut malformed = bytes.clone();
        malformed[offset..offset + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Envelope::decode(&malformed, 33000).is_err());
    }
    for pos in [0, 5, 6, auth - 1, bytes.len() - 1] {
        let mut bad = bytes.clone();
        bad[pos] = 255;
        assert!(Envelope::decode(&bad, 33000).is_err());
    }
    assert!(Envelope::decode(bytes, bytes.len() - 1).is_err());
    assert!(Envelope::decode(&bytes[..bytes.len() - 1], 33000).is_err());
    assert!(Envelope::decode(&[bytes.as_slice(), &[0]].concat(), 33000).is_err());
}

#[test]
fn replacement_preserves_counters_and_invalidates_old_authentication() {
    let w = wallet();
    let mut rows = w.bound();
    let mut block = w.block();
    let wire = w.business(1, native_fields(), 1);
    let receipt = block.apply_row_transaction(&mut rows, &wire).unwrap();
    assert_eq!((receipt.fee_burned, receipt.minimum_fee), (24, 24));
    let sender = &rows[&w.id()];
    assert_eq!(
        (
            sender.balance,
            sender.used,
            sender.spend_seq,
            sender.root_seq
        ),
        (66, 34, 1, 1)
    );
    assert_eq!(rows[&RootAddress([9; 32])], Account::funded(10));
    let env = Envelope::decode(&w.replacement, 33000).unwrap();
    assert_eq!(w.replacement.len(), 32648);
    let rotated = env.verify_root_control(sender, w.id(), &w.domain).unwrap();
    assert_eq!(
        (
            rotated.key_epoch,
            rotated.root_seq,
            rotated.spend_seq,
            rotated.used,
            rotated.balance
        ),
        (2, 2, 1, 34, 66)
    );
    let old_key_next = w.business(1, native_fields(), 2);
    assert!(Envelope::decode(&old_key_next, 33000)
        .unwrap()
        .verify_everyday(&rotated, w.id(), &w.domain)
        .is_err());
    assert!(env
        .verify_root_control(&rotated, w.id(), &w.domain)
        .is_err());
    let before = rows.clone();
    assert!(block.apply_row_transaction(&mut rows, &wire).is_err());
    assert!(block
        .apply_row_transaction(&mut rows, &w.replacement)
        .is_err());
    assert_eq!(rows, before);
}

#[test]
fn randomized_witness_preserves_intent_id_and_checks_domain() {
    let w = wallet();
    let wire = w.business(1, native_fields(), 1);
    let again = w.business(1, native_fields(), 1);
    assert_ne!(wire, again);
    let first = Envelope::decode(&wire, 33000).unwrap();
    let other = Envelope::decode(&again, 33000).unwrap();
    assert_eq!(first.id(ChainHash::Sha3_384), other.id(ChainHash::Sha3_384));
    let bound = w.bound();
    let row = &bound[&w.id()];
    for domain in [
        Domain {
            genesis: [0; 48],
            ..w.domain.clone()
        },
        Domain {
            chain_id: "other".into(),
            ..w.domain.clone()
        },
        Domain {
            protocol_version: 3,
            ..w.domain.clone()
        },
    ] {
        assert!(first.verify_everyday(row, w.id(), &domain).is_err());
    }
    let n = wire.len();
    let mut changed = wire;
    changed[n - 2] ^= 1;
    let bad = Envelope::decode(&changed, 33000).unwrap();
    assert_eq!(bad.id(ChainHash::Sha3_384), other.id(ChainHash::Sha3_384));
    assert!(bad.verify_everyday(row, w.id(), &w.domain).is_err());
}

#[test]
fn numbered_business_envelopes_use_only_the_bound_everyday_key() {
    let w = wallet();
    let rows = w.bound();
    let row = &rows[&w.id()];
    for tag in (1..=3).chain(6..=19) {
        let wire = w.business(tag, business_fields(tag), 1);
        let env = Envelope::decode(&wire, 33000).unwrap();
        assert_eq!(env.scheme(), EVERYDAY);
        env.verify_everyday(row, w.id(), &w.domain).unwrap();
        if tag == 1 {
            assert_eq!(wire.len(), 7426)
        }
    }
}

fn business_fields(tag: u8) -> Vec<u8> {
    let recipient = &[9; 32][..];
    let owner = &[8; 32][..];
    let asset = &[7; 48][..];
    let one = &1u64.to_be_bytes()[..];
    match tag {
        1 => native_fields(),
        2 => memo_payment_fields(),
        3 => [1u32.to_be_bytes(), 0u32.to_be_bytes()].concat(),
        6 => [
            &3u32.to_be_bytes()[..],
            b"USD",
            &1u32.to_be_bytes(),
            &[6],
            &0u32.to_be_bytes(),
            &[0],
            &0u32.to_be_bytes(),
        ]
        .concat(),
        7 => [owner, recipient, asset, one, one, &0u32.to_be_bytes()].concat(),
        8 | 11 => [recipient, asset, one].concat(),
        9 => [recipient, asset, one, &[0]].concat(),
        10 => [asset, one].concat(),
        12 => [
            recipient,
            &[0],
            one,
            &0u32.to_be_bytes(),
            one,
            &2u64.to_be_bytes(),
        ]
        .concat(),
        13 => [asset, owner, recipient, &0u32.to_be_bytes()].concat(),
        14 => [asset, owner].concat(),
        // Account-layer relay authorization only; object and governance codecs verify the inner input.
        15..=19 => b"inner authority fixture".to_vec(),
        _ => panic!("no such business tag"),
    }
}
fn exercise_ordinary_kind(kind: &str, root_budget: u64) -> std::result::Result<(), String> {
    use postfiat_types::*;
    let tag = match kind {
        TRANSFER_TRANSACTION_KIND => 1,
        PAYMENT_V2_TRANSACTION_KIND => 2,
        ACCOUNT_SET_TRANSACTION_KIND => 3,
        ASSET_CREATE_TRANSACTION_KIND => 6,
        TRUST_SET_TRANSACTION_KIND => 7,
        ISSUED_PAYMENT_TRANSACTION_KIND => 8,
        ISSUED_PAYMENT_V2_TRANSACTION_KIND => 9,
        ASSET_BURN_TRANSACTION_KIND => 10,
        ASSET_CLAWBACK_TRANSACTION_KIND => 11,
        ESCROW_CREATE_TRANSACTION_KIND => 12,
        ESCROW_FINISH_TRANSACTION_KIND => 13,
        ESCROW_CANCEL_TRANSACTION_KIND => 14,
        _ => return Err(format!("unassigned account tag or direct input for {kind}")),
    };
    let fields = business_fields(tag);
    let w = wallet();
    let mut rows = w.bound();
    let mut block = w.block();
    block.budget.root_verifications = root_budget;
    let receipt = block
        .apply_row_transaction(&mut rows, &w.business(tag, fields, 1))
        .map_err(|reason| format!("{kind}: {reason}"))?;
    assert_eq!(receipt.scheme, EVERYDAY);
    let row = &rows[&w.id()];
    assert_eq!((row.spend_seq, row.root_seq), (1, 1));
    if tag == 3 {
        assert_eq!((row.flags, row.balance, row.used), (1, 76, 24))
    } else {
        assert_eq!((row.balance, row.used), (66, 34))
    }
    Ok(())
}
#[test]
fn ordinary_account_row_operations_execute_with_the_everyday_key() {
    for kind in [
        postfiat_types::TRANSFER_TRANSACTION_KIND,
        postfiat_types::PAYMENT_V2_TRANSACTION_KIND,
        postfiat_types::ACCOUNT_SET_TRANSACTION_KIND,
    ] {
        exercise_ordinary_kind(kind, 0).unwrap();
    }
}

fn collect_kinds(dir: &Path, kinds: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect_kinds(&path, kinds);
            continue;
        }
        if path.extension().is_none_or(|ext| ext != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(path).unwrap();
        for decl in source.split("pub const ").skip(1) {
            let Some((name, rest)) = decl.split_once(':') else {
                continue;
            };
            if !name.contains("TRANSACTION_KIND") || name.contains(char::is_whitespace) {
                continue;
            }
            let value = rest.split_once('=').expect("constant value").1.trim_start();
            let value = value
                .strip_prefix('"')
                .expect("string kind constant")
                .split_once('"')
                .unwrap()
                .0;
            assert!(kinds.insert(value.to_owned()), "duplicate kind {value}");
        }
    }
}
#[test]
fn every_transaction_kind_accepts_ordinary_everyday_key() {
    run_kind_gate(3);
}

#[test]
fn ordinary_account_never_needs_root_for_any_transaction_kind() {
    run_kind_gate(0);
}

fn run_kind_gate(root_budget: u64) {
    let mut kinds = BTreeSet::new();
    collect_kinds(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../types/src"),
        &mut kinds,
    );
    assert_eq!(kinds.len(), 71);
    // This asset operation has a literal wire name rather than a named kind constant.
    kinds.insert("solana_bridge_proof_v1".into());
    let missing: Vec<_> = kinds
        .iter()
        .filter_map(|kind| exercise_ordinary_kind(kind, root_budget).err())
        .collect();
    assert!(
        missing.is_empty(),
        "{}/{} ordinary kinds executed; missing: {}",
        kinds.len() - missing.len(),
        kinds.len(),
        missing.join(", ")
    );
}

#[test]
#[ignore = "release timing measurement"]
fn measure_account_verification() {
    fn measure(label: &str, size: usize, mut verify: impl FnMut()) {
        use std::time::Instant;
        for _ in 0..10 {
            verify()
        }
        let mut times = Vec::new();
        for _ in 0..101 {
            let t = Instant::now();
            verify();
            times.push(t.elapsed().as_nanos())
        }
        times.sort_unstable();
        println!(
            "{label} bytes={size} samples=101 median_ns={} p95_ns={}",
            times[50], times[95]
        );
    }
    let w = wallet();
    let rows = w.bound();
    let row = &rows[&w.id()];
    for (label, wire, state) in [
        ("appointment", &w.appointment, &Account::funded(180)),
        ("replacement", &w.replacement, row),
    ] {
        measure(label, wire.len(), || {
            Envelope::decode(wire, 33000)
                .unwrap()
                .verify_root_control(state, w.id(), &w.domain)
                .unwrap();
        });
    }
    let wire = w.business(1, native_fields(), 1);
    measure("native_payment", wire.len(), || {
        Envelope::decode(&wire, 33000)
            .unwrap()
            .verify_everyday(row, w.id(), &w.domain)
            .unwrap()
    });
}

#[test]
fn offline_cli_emits_verifiable_controls_and_restores_public_key() {
    use std::process::Command;
    let files = tempfile::tempdir().unwrap();
    let cli = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_postfiat-root-account"))
            .args(args)
            .current_dir(files.path())
            .output()
            .unwrap()
    };
    let genesis = "2a".repeat(48);
    let root = cli(&["create", "pftl-test-1", &genesis, "2", "root.json"]);
    assert!(root.status.success());
    let id: RootAddress = std::str::from_utf8(&root.stdout)
        .unwrap()
        .trim_end()
        .parse()
        .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            files
                .path()
                .join("root.json")
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o077,
            0
        );
    }
    assert!(!cli(&["create", "pftl-test-1", &genesis, "2", "root.json"])
        .status
        .success());
    for pair in [["online-a", "public-a"], ["online-b", "public-b"]] {
        assert!(cli(&["everyday", pair[0], pair[1]]).status.success());
    }
    assert!(cli(&["export-public", "online-a", "restored"])
        .status
        .success());
    let read = |path: &str| std::fs::read(files.path().join(path)).unwrap();
    assert_eq!(read("restored"), read("public-a"));
    let appointment = [
        "appoint",
        "pftl-test-1",
        &genesis,
        "2",
        "root.json",
        "public-a",
        "80",
        "first.bin",
    ];
    assert!(cli(&appointment).status.success());
    let mut wrong = appointment;
    wrong[1] = "other-domain";
    wrong[7] = "wrong.bin";
    assert!(!cli(&wrong).status.success());
    assert!(!files.path().join("wrong.bin").exists());
    assert!(cli(&[
        "replace",
        "pftl-test-1",
        &genesis,
        "2",
        "root.json",
        "public-b",
        "2",
        "1",
        "0",
        "second.bin"
    ])
    .status
    .success());
    let w = wallet();
    let mut block = w.block();
    let mut rows = Rows::from([(id, Account::funded(180))]);
    block
        .apply_row_transaction(&mut rows, &read("first.bin"))
        .unwrap();
    let replacement = read("second.bin");
    let preview = Envelope::decode(&replacement, 33000)
        .unwrap()
        .verify_root_control(&rows[&id], id, &w.domain)
        .unwrap();
    assert_eq!(preview.everyday_key(), Some(read("public-b").as_slice()));
}
