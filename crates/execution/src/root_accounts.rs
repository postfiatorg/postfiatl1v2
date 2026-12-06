//! Apply a verified root control on the existing asset execution overlay.
use postfiat_crypto_provider::{bytes_to_hex, signature::validate_public_key};
use postfiat_types::{
    root_accounts::{EVERYDAY, ROOT},
    AssetTransactionOperation, EverydayKeyAppointment, LedgerState, RootAuthority,
    SignedAssetTransaction,
};

pub(super) fn verify_control_signature(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    use postfiat_crypto_provider::{hash_bytes, signature::verify, TX_SIGNATURE_CONTEXT};
    use std::{collections::VecDeque, sync::Mutex};

    if key.len() != ROOT.public_key_len() || signature.len() != ROOT.signature_len() {
        return false;
    }
    static VERIFIED: Mutex<VecDeque<Vec<u8>>> = Mutex::new(VecDeque::new());
    let digest = hash_bytes(
        "postfiat.account.root.verified.v1",
        &[key, signature, message].concat(),
    );
    let cache = || {
        VERIFIED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    };
    if cache().contains(&digest) {
        return true;
    }
    if verify(ROOT, key, TX_SIGNATURE_CONTEXT, message, signature).is_err() {
        return false;
    }
    let mut entries = cache();
    if entries.len() >= 2 * postfiat_types::root_accounts::MAX_PENDING_ROOT_CONTROLS {
        entries.pop_front();
    }
    entries.push_back(digest);
    true
}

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
    let guard = ledger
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
        .filter(|r| r.epoch == edit.epoch && r.guard != edit.enabled)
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
