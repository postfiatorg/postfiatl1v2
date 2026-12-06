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
    owners.insert(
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
        free_edit,
        protection_fees,
        root_public_key_hex: tx.public_key_hex.clone(),
        everyday_scheme: EVERYDAY.algorithm_id().into(),
        epoch,
    });
    Ok(())
}
