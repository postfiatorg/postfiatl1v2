//! Apply a verified root control on the existing asset execution overlay.
use postfiat_crypto_provider::{bytes_to_hex, signature::validate_public_key};
use postfiat_types::{
    root_accounts::ROOT, AssetTransactionOperation, EverydayKeyAppointment, LedgerState,
    RootAuthority, SignedAssetTransaction,
};

pub(super) fn verify_control_signature(key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    use crate::verification::verify;
    use postfiat_crypto_provider::{hash_bytes, TX_SIGNATURE_CONTEXT};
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
    let mut rotated_root = current.and_then(|a| a.epochs.last()?.rotated_root.clone());
    if let Some(rotation) = &op.rotation {
        let invalid = (
            "invalid_root_rotation",
            "expected fresh, countersigned successor root".to_string(),
        );
        let authority = current.filter(|_| !first).ok_or_else(|| invalid.clone())?;
        let next = &rotation.next_root_hex;
        if next == &authority.root_public_key_hex
            || authority
                .epochs
                .iter()
                .any(|row| row.rotated_root.as_ref() == Some(next))
        {
            return Err(invalid);
        }
        let pk = postfiat_crypto_provider::hex_to_bytes(next).map_err(|_| invalid.clone())?;
        if bytes_to_hex(&pk) != *next {
            return Err(invalid);
        }
        let proof = rotation.acceptance().map_err(|_| invalid.clone())?;
        let body = op.rotation_bytes(
            &tx.unsigned.chain_id,
            &tx.unsigned.genesis_hash,
            tx.unsigned.protocol_version,
            authority.active_root(),
            next,
        );
        postfiat_crypto_provider::signature::verify(
            ROOT,
            &pk,
            postfiat_types::root_accounts::ROTATION_CONTEXT,
            &body,
            &proof,
        )
        .map_err(|_| invalid)?;
        rotated_root = Some(next.clone());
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
    let scheme = op.scheme().map_err(|e| ("bad_everyday_key", e))?;
    if !ledger.allows_appointment(scheme, block_height) {
        return Err((
            "everyday_scheme_retired",
            "appointment requires an active scheme and current epoch".into(),
        ));
    }
    if bytes_to_hex(&key) == tx.public_key_hex || rotated_root.as_ref() == Some(&bytes_to_hex(&key))
    {
        return Err((
            "bad_everyday_key",
            "choose an independent everyday key".into(),
        ));
    }
    validate_public_key(scheme, &key).map_err(|e| ("bad_everyday_key", e.to_string()))?;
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
    // A closed last row survives deactivation. Only replacement may resume it.
    let resume = !first
        && account.public_key_hex.is_none()
        && account
            .root_authority
            .as_ref()
            .and_then(|a| a.epochs.last())
            .is_some_and(|row| {
                row.epoch == op.epoch
                    && !row.public_key_hex.is_empty()
                    && row.superseded_at_height.is_some()
            });
    let mut epochs = advance_epoch(
        account,
        epoch,
        &key_hex,
        scheme.algorithm_id(),
        guard,
        block_height,
        resume,
    )?;
    epochs.last_mut().expect("appended epoch").rotated_root = rotated_root;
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
        everyday_scheme: scheme.algorithm_id().into(),
        epoch,
    });
    Ok(())
}

fn advance_epoch(
    account: &mut postfiat_types::Account,
    epoch: u64,
    public_key_hex: &str,
    scheme: &str,
    guard: bool,
    height: u64,
    resume: bool,
) -> Result<Vec<postfiat_types::root_accounts::EverydayEpoch>, (&'static str, String)> {
    let prior = account.root_authority.as_mut();
    if prior.as_deref().is_some_and(|a| {
        a.epoch != a.epochs.len() as u64
            || a.epochs.last().is_some_and(|r| {
                r.superseded_at_height
                    .is_some_and(|end| !resume || end > height)
                    || r.active_from_height > height
            })
    }) {
        return Err(("bad_key_history", "incomplete everyday key history".into()));
    }
    let mut epochs = prior
        .map(|a| std::mem::take(&mut a.epochs))
        .unwrap_or_default();
    if let Some(last) = epochs.last_mut() {
        last.superseded_at_height.get_or_insert(height);
    }
    epochs.push(postfiat_types::root_accounts::EverydayEpoch {
        rotated_root: epochs.last().and_then(|row| row.rotated_root.clone()),
        epoch,
        public_key_hex: public_key_hex.into(),
        everyday_scheme: scheme.into(),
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
                && (r.guard != edit.enabled || authority.spending.limit != edit.spending_limit())
        })
        .ok_or((
            "bad_guard_edit",
            "guard edit requires the current epoch and a changed policy".into(),
        ))?;
    let key = row.public_key_hex.clone();
    let scheme = row.everyday_scheme.clone();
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
    let epochs = advance_epoch(account, epoch, &key, &scheme, edit.enabled, height, false)?;
    let auth = account.root_authority.as_mut().expect("checked authority");
    auth.spending.limit = edit.spending_limit();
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

fn verify_payment_mode(
    sender: &postfiat_types::Account,
    tx: &SignedAssetTransaction,
    op: &postfiat_types::RootPayment,
    retired: bool,
) -> Result<(), (&'static str, String)> {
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
            crate::verification::verify(
                postfiat_types::root_accounts::everyday_scheme(&auth.everyday_scheme)
                    .ok_or(("bad_key_epoch", "unrecognized appointment".into()))?,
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
    verify_payment_mode(
        sender,
        tx,
        op,
        ledger.requires_account_recovery(sender, height),
    )?;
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
    bind_recovered_account(sender, &tx.public_key_hex, height);
    sender.balance = after;
    ledger.ensure_account(&op.recipient).balance = credit;
    Ok(())
}

/// Apply the root sequence of a separately authenticated governance relay after retirement.
pub fn authorize_recovered_relay(
    hash: postfiat_types::root_accounts::ChainHash,
    ledger: &LedgerState,
    payer: &mut postfiat_types::Account,
    fee: &postfiat_types::root_accounts::GovernanceRelayFee,
    height: u64,
) -> Result<(), &'static str> {
    let authority = payer.root_authority.as_ref();
    if !ledger.requires_account_recovery(payer, height)
        || !crate::deposit_authority::root_matches(hash, payer, &fee.public_key_hex)
        || authority.map_or(0, |a| a.epoch) != fee.epoch
        || authority.map_or(0, |a| a.root_sequence()).checked_add(1) != Some(fee.sequence)
    {
        return Err("governance recovery payer root, epoch or sequence differs");
    }
    bind_recovered_account(payer, &fee.public_key_hex, height);
    let auth = payer.root_authority.as_mut().expect("bound recovery root");
    auth.root_sequence = (fee.sequence != auth.epoch).then_some(fee.sequence);
    Ok(())
}

pub(super) fn bind_recovered_account(
    sender: &mut postfiat_types::Account,
    public_key_hex: &str,
    height: u64,
) {
    if sender.root_authority.as_ref().is_none_or(|a| a.epoch == 0) {
        sender.root_authority = Some(RootAuthority {
            root_sequence: None,
            spending: Default::default(),
            epochs: vec![postfiat_types::root_accounts::EverydayEpoch {
                rotated_root: None,
                epoch: 1,
                public_key_hex: String::new(),
                everyday_scheme: String::new(),
                guard: false,
                active_from_height: height,
                superseded_at_height: None,
            }],
            free_edit: false,
            protection_fees: 0,
            root_public_key_hex: public_key_hex.to_owned(),
            everyday_scheme: String::new(),
            epoch: 1,
        });
    }
}

pub(super) fn verify_business(
    ledger: &LedgerState,
    tx: &SignedAssetTransaction,
    auth: &postfiat_types::RootBusinessAuthorization,
    height: u64,
) -> Result<(), &'static str> {
    verify_business_approval(ledger, &tx.unsigned.source, auth, height, || {
        tx.unsigned.business_approval_bytes(auth.epoch)
    })
}

pub(super) fn verify_business_approval(
    ledger: &LedgerState,
    source: &str,
    auth: &postfiat_types::RootBusinessAuthorization,
    height: u64,
    message: impl FnOnce() -> Vec<u8>,
) -> Result<(), &'static str> {
    let payer = ledger.account(source).ok_or("missing_sender")?;
    if auth.epoch != payer.root_authority.as_ref().map_or(0, |a| a.epoch) {
        return Err("bad_key_epoch");
    }
    match (
        &auth.everyday_approval,
        ledger.requires_account_recovery(payer, height),
    ) {
        (Some(approval), false) => {
            let current = payer
                .root_authority
                .as_ref()
                .ok_or("missing_account_authority")?;
            let scheme = postfiat_types::root_accounts::everyday_scheme(&current.everyday_scheme)
                .ok_or("bad_key_epoch")?;
            let pk = postfiat_crypto_provider::hex_to_bytes(
                payer
                    .public_key_hex
                    .as_deref()
                    .ok_or("missing_everyday_key")?,
            )
            .map_err(|_| "bad_everyday_key")?;
            let sig =
                postfiat_crypto_provider::hex_to_bytes(approval).map_err(|_| "bad_signature")?;
            crate::verification::verify(
                scheme,
                &pk,
                b"postfiat.account.business.approval.v1",
                &message(),
                &sig,
            )
            .map_err(|_| "bad_signature")
        }
        (None, true) => Ok(()),
        _ => Err("bad_payment_mode"),
    }
}

pub(super) fn recoverable_object(
    ledger: &LedgerState,
    op: &postfiat_types::RecoverOwnedObject,
    height: u64,
) -> Option<usize> {
    let holder = ledger.account(&op.account)?;
    if holder.root_authority.as_ref()?.epoch != op.epoch {
        return None;
    }
    let idx = ledger
        .owned_objects
        .iter()
        .position(|object| object.id == op.input.id && object.version == op.input.version)?;
    let object = &ledger.owned_objects[idx];
    let key = postfiat_crypto_provider::hex_to_bytes(&object.owner_pubkey_hex).ok()?;
    if let Some(descriptor) = postfiat_types::root_accounts::object_key::ObjectKey::decode(&key) {
        if descriptor.owner.to_string() != op.account || !ledger.everyday_retired(height) {
            return None;
        }
    } else {
        let binding = ledger.everyday_key_owners.as_ref()?.get(
            &postfiat_types::root_accounts::everyday_key_fingerprint(&key),
        )?;
        if !ledger.everyday_retired(height)
            || binding.owner != op.account
            || key.len() != postfiat_types::root_accounts::EVERYDAY.public_key_len()
        {
            return None;
        }
    }
    if let Some(encoded) = &op.rebind_descriptor {
        let incoming = postfiat_crypto_provider::hex_to_bytes(encoded).ok()?;
        let descriptor = postfiat_types::root_accounts::object_key::ObjectKey::decode(&incoming)?;
        let next_height = height.checked_add(1)?;
        if descriptor.owner.to_string() != op.account
            || descriptor.scheme != postfiat_types::root_accounts::EVERYDAY
            || ledger.everyday_retired(next_height)
            || !ledger.allows_appointment(descriptor.scheme, next_height)
            || postfiat_crypto_provider::signature::validate_public_key(
                descriptor.scheme,
                descriptor.public_key,
            )
            .is_err()
        {
            return None;
        }
        if let Some(policy) = &ledger.fastpay_recovery_policy {
            super::check_fastpay_suites(policy, next_height, false).ok()?;
        }
    }
    if object.owner_address.as_deref() != Some(&op.account)
        || object.asset != op.asset
        || object.value != op.amount
    {
        return None;
    }
    if op.asset != super::OWNED_NATIVE_ASSET {
        super::validate_owned_issued_movement(ledger, &op.asset, &op.account, &op.account, height)
            .ok()?;
        if op.rebind_descriptor.is_none() {
            let mut staged = ledger.clone();
            staged.owned_objects.remove(idx);
            super::credit_owned_issued(&mut staged, &op.account, &op.asset, op.amount, height)
                .ok()?;
        }
    }
    if super::owned_version_reserved(ledger, &op.input) {
        return None;
    }
    Some(idx)
}

pub(super) fn claim_business_fee(
    genesis: &postfiat_types::Genesis,
    ledger: &mut LedgerState,
    tx: &SignedAssetTransaction,
    height: u64,
    compatibility: super::AssetExecutionCompatibility,
) -> Option<(u64, u64)> {
    let unsigned = &tx.unsigned;
    let payer = ledger.account(&unsigned.source)?;
    let current = payer.root_authority.as_ref()?;
    if genesis.root_account_hash.is_none()
        || current.epoch == 0
        || unsigned.root_epoch() != Some(current.epoch)
        || current.root_sequence().checked_add(1)? != unsigned.sequence
        || tx.algorithm_id != ROOT.algorithm_id()
        || unsigned.signature_algorithm_id != ROOT.algorithm_id()
        || unsigned.chain_id != genesis.chain_id
        || unsigned.genesis_hash != super::genesis_hash(genesis)
        || unsigned.protocol_version != genesis.protocol_version
        || unsigned.address_namespace != postfiat_types::ADDRESS_NAMESPACE
    {
        return None;
    }
    tx.validate_for_account_schemes(
        !compatibility.bridge_verification_rules_active(height),
        &super::account_schemes(genesis, true),
    )
    .ok()?;
    if super::destination_address_rejection_for_genesis(
        genesis,
        &super::asset_transaction_destination_addresses(tx),
    )
    .is_some()
    {
        return None;
    }
    let key = postfiat_crypto_provider::hex_to_bytes(&tx.public_key_hex).ok()?;
    let signature = postfiat_crypto_provider::hex_to_bytes(&tx.signature_hex).ok()?;
    super::verify_account_signature(
        genesis,
        ledger,
        &unsigned.source,
        ROOT,
        &key,
        &unsigned.signing_bytes(),
        &signature,
        Some(height),
    )
    .ok()?;
    match (&unsigned.operation, &unsigned.root_business) {
        (AssetTransactionOperation::RecoverOwnedObject(op), None) => {
            recoverable_object(ledger, op, height)?;
        }
        (AssetTransactionOperation::RootPayment(payment), None) => {
            verify_payment_mode(
                payer,
                tx,
                payment,
                ledger.requires_account_recovery(payer, height),
            )
            .ok()?;
        }
        (_, Some(auth)) => verify_business(ledger, tx, auth, height).ok()?,
        _ => return None,
    }
    let minimum = super::minimum_asset_transaction_fee_for_ledger_with_compatibility(
        ledger,
        tx,
        height,
        compatibility,
    );
    let expansion = super::asset_transaction_state_expansion_fee_with_compatibility(
        ledger,
        tx,
        height,
        compatibility,
    );
    let payer = ledger.account_mut(&unsigned.source)?;
    let balance = payer.balance.checked_sub(unsigned.fee)?;
    if unsigned.fee < minimum
        || super::account_reserve_violation(&unsigned.source, balance).is_some()
    {
        return None;
    }
    let binding = payer.root_authority.as_mut()?;
    payer.balance = balance;
    binding.root_sequence = (unsigned.sequence != binding.epoch).then_some(unsigned.sequence);
    Some((minimum, expansion))
}
