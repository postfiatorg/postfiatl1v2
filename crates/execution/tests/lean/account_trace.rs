//! Account execution after appointment. Guard edits and metering start at the
//! authenticated envelope boundary. Direct deposits verify both wire signatures.
use crate::{
    check_guarded_debit, deposit_authority::VerifiedDeposit, root_accounts::apply_fastpay_guard,
};
use postfiat_crypto_provider::{bytes_to_hex, signature};
use postfiat_types::{
    root_accounts::{deposit, ChainHash, RootAddress, EVERYDAY},
    Account, FastPayGuardEdit, Genesis, LedgerState, RootAuthority,
};

fn state(l: &LedgerState, source: &str) -> String {
    let a = l.account(source).unwrap().root_authority.as_ref().unwrap();
    let history = a
        .epochs
        .iter()
        .map(|e| {
            format!(
                "{}-{}",
                e.active_from_height,
                e.superseded_at_height.map_or("-".into(), |x| x.to_string())
            )
        })
        .collect::<Vec<_>>()
        .join("+");
    format!(
        "{},{},{},{},{},{},{}",
        a.epoch,
        a.root_sequence(),
        a.epochs.last().unwrap().guard,
        a.spending.limit.map_or("-".into(), |x| x.to_string()),
        a.spending.window,
        a.spending.used,
        history
    )
}

#[test]
#[ignore = "trace producer for lean_account_gov_v1_conformance"]
fn export() {
    let hash = ChainHash::Sha384;
    let root = signature::root_key_from_seeds(&[96; 96]);
    let day = signature::keygen_from_seed(EVERYDAY, &[97; 32]).unwrap();
    let source =
        RootAddress::derive(hash, root.public_key.as_slice().try_into().unwrap()).to_string();
    let mut account = Account::new(&source, 10000, Some(bytes_to_hex(&day.public_key)));
    account.root_authority = Some(RootAuthority {
        root_sequence: None,
        spending: Default::default(),
        epochs: vec![],
        free_edit: true,
        protection_fees: 0,
        root_public_key_hex: bytes_to_hex(&root.public_key),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch: 1,
    });
    let mut ledger = LedgerState::new(vec![account]);
    crate::tests::initialize_appointment_index(&mut ledger);
    ledger.everyday_retirement_height = Some(10);
    let mut g = Genesis::new("lean-account");
    g.root_account_hash = Some(hash);
    g.account_window_blocks = std::num::NonZeroU64::new(5);
    let mut rows = Vec::new();
    for (height, epoch) in [(1, 1), (2, 2)] {
        let before = state(&ledger, &source);
        let edit = FastPayGuardEdit {
            account: source.clone(),
            epoch,
            enabled: true,
            limit: Some(100),
        };
        let op = postfiat_types::AssetTransactionOperation::SetFastPayGuard(edit.clone());
        let fee = u64::from(!op.has_prepaid_edit(ledger.account(&source).unwrap()));
        let result =
            apply_fastpay_guard(&mut ledger, &edit, height, fee).map_or_else(|e| e.0, |_| "ok");
        let remaining = ledger
            .account(&source)
            .unwrap()
            .root_authority
            .as_ref()
            .unwrap()
            .free_edit;
        rows.push(format!(
            "{before}|guard {height} {epoch} 100|{result}|{}|edit {fee} {remaining}",
            state(&ledger, &source)
        ));
    }
    for (height, debit) in [(3, 60), (4, 41), (5, 40), (6, 100)] {
        let before = state(&ledger, &source);
        let result = check_guarded_debit(
            &g,
            ledger.account_mut(&source).unwrap(),
            height,
            debit,
            false,
        )
        .err()
        .unwrap_or("ok");
        rows.push(format!(
            "{before}|debit {height} {debit}|{result}|{}",
            state(&ledger, &source)
        ));
    }

    let body = b"ordered deposit fixture";
    let encode = |dual: bool| {
        let sign = |pair: &signature::SignatureKeyPair, slot| {
            signature::sign(
                pair.scheme,
                &pair.private_key,
                deposit::CONTEXT,
                &deposit::signing_bytes(body, 2, dual, slot),
            )
            .unwrap()
        };
        let everyday = dual.then(|| sign(&day, 0));
        deposit::DepositWitness {
            epoch: 2,
            root_key: &root.public_key,
            everyday: everyday.as_deref(),
            root: &sign(&root, u8::from(dual)),
        }
        .encode()
    };
    let dual = encode(true);
    let recovery = encode(false);
    for (height, sequence, both, tampered) in [
        (8, 3, false, false),
        (8, 3, true, true),
        (9, 3, true, false),
        (9, 3, true, false),
        (10, 4, true, false),
        (10, 4, false, false),
        (11, 4, false, false),
    ] {
        let before = state(&ledger, &source);
        let (key, witness) = if both {
            (&day.public_key, &dual)
        } else {
            (&root.public_key, &recovery)
        };
        let signed_body: &[u8] = if tampered { b"changed" } else { body };
        let result = if let Some(verified) = VerifiedDeposit::verify(
            hash,
            &ledger,
            &source,
            key,
            signed_body,
            witness,
            height,
            sequence,
            Some(500),
        ) {
            verified.commit(ledger.account_mut(&source).unwrap(), height, sequence);
            "ok"
        } else {
            "rejected"
        };
        rows.push(format!(
            "{before}|deposit {height} {sequence} {both} {tampered}|{result}|{}",
            state(&ledger, &source)
        ));
    }
    std::fs::write(
        std::env::var_os("LEAN_TRACE_FILE").unwrap(),
        rows.join("\n") + "\n",
    )
    .unwrap();
}
