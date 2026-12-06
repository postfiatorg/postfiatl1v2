//! Apply a verified root control on the existing asset execution overlay.
use postfiat_crypto_provider::{bytes_to_hex, signature::validate_public_key};
use postfiat_types::{
    root_accounts::{EVERYDAY, ROOT},
    AssetTransactionOperation, EverydayKeyAppointment, LedgerState, RootAuthority,
    SignedAssetTransaction,
};

pub(super) fn apply_control(
    ledger: &mut LedgerState,
    tx: &SignedAssetTransaction,
    op: &EverydayKeyAppointment,
    block_height: u64,
) -> Result<(), (&'static str, String)> {
    if tx.algorithm_id != ROOT.algorithm_id() {
        return Err(("bad_root_scheme", "control requires the root scheme".into()));
    }
    let account = ledger
        .account(&op.account)
        .ok_or(("missing_sender", "missing account".into()))?;
    let current = account.root_authority.as_ref();
    let first = matches!(
        &tx.unsigned.operation,
        AssetTransactionOperation::AppointEverydayKey(_)
    );
    let current_epoch = current.map_or(0, |a| a.epoch);
    if first != (current_epoch == 0) || op.epoch != current_epoch {
        return Err((
            "bad_key_epoch",
            "control does not match current appointment".into(),
        ));
    }
    let mut spending = current.map(|a| a.spending).unwrap_or_default();
    if first {
        spending.limit = op.initial_limit;
    }
    let free_edit = first || (current.is_some_and(|a| a.free_edit) && tx.unsigned.fee > 0);
    let protection_fees = current.map_or(0, |a| a.protection_fees);
    let epoch = op
        .epoch
        .checked_add(1)
        .ok_or(("epoch_overflow", "key epoch exhausted".into()))?;
    let key = op
        .everyday_key()
        .map_err(|e| ("bad_everyday_key", e.to_string()))?;
    validate_public_key(EVERYDAY, &key).map_err(|e| ("bad_everyday_key", e.to_string()))?;
    let key_hex = bytes_to_hex(&key);
    let fingerprint = postfiat_types::root_accounts::everyday_key_fingerprint(&key);
    let owners = ledger.everyday_key_owners.as_mut().ok_or((
        "root_profile_inactive",
        "missing genesis appointment index".into(),
    ))?;
    if owners.contains_key(&fingerprint) {
        return Err((
            "everyday_key_in_use",
            "everyday key already appointed".into(),
        ));
    }
    op.verify_consent(
        &tx.unsigned.chain_id,
        &tx.unsigned.genesis_hash,
        tx.unsigned.protocol_version,
    )
    .map_err(|error| ("invalid_appointment_consent", error))?;
    let guard = op.initial_limit.is_some()
        || ledger
            .account(&op.account)
            .and_then(|a| a.root_authority.as_ref())
            .and_then(|a| a.epochs.last())
            .is_some_and(|e| e.guard);
    let account = ledger.account_mut(&op.account).expect("checked account");
    let epochs = advance_epoch(account, epoch, &key_hex, guard, block_height)?;
    ledger
        .everyday_key_owners
        .as_mut()
        .expect("checked index")
        .insert(
            fingerprint,
            postfiat_types::root_accounts::KeyAppointment {
                owner: op.account.clone(),
                epoch,
            },
        );
    let account = ledger
        .account_mut(&op.account)
        .expect("account checked above");
    account.public_key_hex = Some(key_hex);
    account.root_authority = Some(RootAuthority {
        root_sequence: None,
        spending,
        epochs,
        free_edit,
        protection_fees,
        root_public_key_hex: tx.public_key_hex.clone(),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch,
    });
    Ok(())
}

fn advance_epoch(
    account: &mut postfiat_types::Account,
    epoch: u64,
    public_key_hex: &str,
    guard: bool,
    height: u64,
) -> Result<Vec<postfiat_types::root_accounts::EverydayEpoch>, (&'static str, String)> {
    let prior = account.root_authority.as_mut();
    if prior.as_deref().is_some_and(|a| {
        a.epoch != a.epochs.len() as u64
            || a.epochs
                .last()
                .is_some_and(|r| r.superseded_at_height.is_some() || r.active_from_height > height)
    }) {
        return Err(("bad_key_history", "incomplete everyday key history".into()));
    }
    let mut epochs = prior
        .map(|a| std::mem::take(&mut a.epochs))
        .unwrap_or_default();
    if let Some(last) = epochs.last_mut() {
        last.superseded_at_height = Some(height);
    }
    epochs.push(postfiat_types::root_accounts::EverydayEpoch {
        epoch,
        public_key_hex: public_key_hex.into(),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        guard,
        active_from_height: height,
        superseded_at_height: None,
    });
    Ok(epochs)
}

/// Called after the normal root signature, sequence and protective-fee checks.
pub(super) fn apply_fastpay_guard(
    ledger: &mut LedgerState,
    edit: &postfiat_types::FastPayGuardEdit,
    height: u64,
    fee: u64,
) -> Result<(), (&'static str, String)> {
    let account = ledger
        .account(&edit.account)
        .ok_or(("missing_sender", "missing account".into()))?;
    let authority = account
        .root_authority
        .as_ref()
        .ok_or(("bad_key_epoch", "missing authority".into()))?;
    let row = authority
        .epochs
        .last()
        .filter(|r| {
            r.epoch == edit.epoch
                && (r.guard != edit.enabled || authority.spending.limit != edit.limit)
        })
        .ok_or((
            "bad_guard_edit",
            "guard edit requires the current epoch and a changed policy".into(),
        ))?;
    let key = row.public_key_hex.clone();
    let fingerprint = postfiat_types::root_accounts::everyday_key_fingerprint(
        &postfiat_crypto_provider::hex_to_bytes(&key)
            .map_err(|_| ("bad_everyday_key", "invalid key".into()))?,
    );
    let epoch = edit
        .epoch
        .checked_add(1)
        .ok_or(("epoch_overflow", "key epoch exhausted".into()))?;
    if !ledger
        .everyday_key_owners
        .as_ref()
        .and_then(|m| m.get(&fingerprint))
        .is_some_and(|b| b.owner == edit.account && b.epoch == edit.epoch)
    {
        return Err(("bad_key_epoch", "appointment index mismatch".into()));
    }
    let account = ledger.account_mut(&edit.account).expect("checked account");
    let epochs = advance_epoch(account, epoch, &key, edit.enabled, height)?;
    let auth = account.root_authority.as_mut().expect("checked authority");
    auth.spending.limit = edit.limit;
    auth.epochs = epochs;
    auth.epoch = epoch;
    auth.free_edit &= fee != 0;
    ledger
        .everyday_key_owners
        .as_mut()
        .expect("checked index")
        .get_mut(&fingerprint)
        .expect("checked binding")
        .epoch = epoch;
    Ok(())
}

/// The outer verifier has authenticated the address root and its next sequence.
pub(super) fn apply_payment(
    ledger: &mut LedgerState,
    tx: &SignedAssetTransaction,
    op: &postfiat_types::RootPayment,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let sender = ledger
        .account(&op.account)
        .ok_or(("missing_sender", "missing payment account".into()))?;
    let retired = ledger.everyday_retired(height);
    match (&op.everyday_approval, retired) {
        (Some(approval), false) => {
            let auth = sender
                .root_authority
                .as_ref()
                .ok_or(("bad_key_epoch", "missing appointment".into()))?;
            let key = sender
                .public_key_hex
                .as_ref()
                .and_then(|s| postfiat_crypto_provider::hex_to_bytes(s).ok())
                .ok_or(("bad_everyday_key", "missing appointed key".into()))?;
            let sig = postfiat_crypto_provider::hex_to_bytes(approval)
                .map_err(|_| ("bad_signature", "invalid approval".into()))?;
            let unsigned = &tx.unsigned;
            postfiat_crypto_provider::signature::verify(
                EVERYDAY,
                &key,
                b"postfiat.account.payment.approval.v1",
                &op.approval_bytes(
                    &unsigned.chain_id,
                    &unsigned.genesis_hash,
                    unsigned.protocol_version,
                    unsigned.sequence,
                    unsigned.fee,
                ),
                &sig,
            )
            .map_err(|_| ("bad_signature", "invalid everyday payment approval".into()))?;
            if auth.epoch != op.epoch {
                return Err(("bad_key_epoch", "payment epoch mismatch".into()));
            }
        }
        (None, true) => {}
        _ => {
            return Err((
                "bad_payment_mode",
                "payment witnesses do not match scheme policy".into(),
            ))
        }
    }
    let after = sender.balance.checked_sub(op.amount).ok_or((
        "insufficient_funds",
        "payment amount exceeds balance".into(),
    ))?;
    let recipient_balance = if op.account == op.recipient {
        after
    } else {
        ledger.account(&op.recipient).map_or(0, |a| a.balance)
    };
    let credit = recipient_balance
        .checked_add(op.amount)
        .ok_or(("balance_overflow", "recipient balance overflow".into()))?;
    if (op.account != op.recipient && after < super::ACCOUNT_RESERVE)
        || credit < super::ACCOUNT_RESERVE
    {
        return Err((
            "below_account_reserve",
            "payment must preserve the account reserve".into(),
        ));
    }
    let sender = ledger.account_mut(&op.account).expect("checked sender");
    if sender.root_authority.as_ref().is_none_or(|a| a.epoch == 0) {
        sender.root_authority = Some(RootAuthority {
            root_sequence: None,
            spending: Default::default(),
            epochs: vec![postfiat_types::root_accounts::EverydayEpoch {
                epoch: 1,
                public_key_hex: String::new(),
                everyday_scheme: String::new(),
                guard: false,
                active_from_height: height,
                superseded_at_height: None,
            }],
            free_edit: false,
            protection_fees: 0,
            root_public_key_hex: tx.public_key_hex.clone(),
            everyday_scheme: String::new(),
            epoch: 1,
        });
    }
    sender.balance = after;
    ledger.ensure_account(&op.recipient).balance = credit;
    Ok(())
}
