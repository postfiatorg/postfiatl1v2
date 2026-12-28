pub fn nft_transfer_issuer_fee_terms(
    ledger: &LedgerState,
    operation: &NftTransferOperation,
) -> Result<(String, u64), (&'static str, String)> {
    let nft = ledger.nft(&operation.nft_id).ok_or_else(|| {
        (
            "missing_nft",
            format!("nft `{}` does not exist", operation.nft_id),
        )
    })?;
    if nft.burned {
        return Err(("nft_burned", "nft is burned".to_string()));
    }
    if nft.owner != operation.from {
        return Err((
            "nft_owner_mismatch",
            "nft_transfer from does not match current owner".to_string(),
        ));
    }
    if nft.collection_flags & NFT_COLLECTION_FLAG_TRANSFER_LOCKED != 0 {
        return Err((
            "nft_collection_transfer_locked",
            "nft collection policy does not allow owner transfer".to_string(),
        ));
    }
    let issuer_transfer_fee = if operation.from == nft.issuer {
        0
    } else {
        nft.issuer_transfer_fee
    };
    Ok((nft.issuer.clone(), issuer_transfer_fee))
}

include!("nft_offers.rs");

fn apply_nft_operation(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedNftTransaction,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Result<(), (&'static str, String)> {
    let scaling_active = compatibility.nft_scaling_v1_active(block_height);
    if scaling_active {
        migrate_nfts_to_keyed_state_if_needed(ledger, block_height, compatibility);
    }
    match &transaction.unsigned.operation {
        NftTransactionOperation::NftOffer(op) => {
            if !scaling_active {
                return Err(("nft_offer_inactive", "requires keyed NFT state".into()));
            }
            apply_nft_offer(genesis, ledger, transaction, op, block_height)
        }
        NftTransactionOperation::NftMint(operation) => {
            if transaction.unsigned.transaction_kind != NFT_MINT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nft_mint transaction kind mismatch".to_string(),
                ));
            }
            if ledger.account(&operation.owner).is_none() {
                return Err((
                    "missing_owner",
                    format!("nft owner `{}` does not exist", operation.owner),
                ));
            }
            let mut nft = NftDefinition::new(
                &genesis.chain_id,
                operation.issuer.clone(),
                operation.collection_id.clone(),
                operation.serial,
                operation.owner.clone(),
                operation.metadata_hash.clone(),
            )
            .map_err(|error| ("bad_nft_definition", error))?;
            nft.metadata_uri = operation.metadata_uri.clone();
            nft.flags = operation.flags;
            nft.collection_flags = operation.collection_flags;
            nft.issuer_transfer_fee = operation.issuer_transfer_fee;
            nft.validate_for_chain(&genesis.chain_id)
                .map_err(|error| ("bad_nft_definition", error))?;
            if scaling_active {
                if operation.serial & postfiat_types::NFT_MIGRATED_SERIAL_BIT != 0 {
                    return Err((
                        "nft_migrated_serial_reserved",
                        "nft serials with the migrated-serial bit are reserved for migrated records"
                            .to_string(),
                    ));
                }
                if ledger.used_nft_serials.contains_key(&nft.nft_id) {
                    return Err((
                        "nft_serial_already_used",
                        format!("nft serial `{}` was already used", nft.nft_id),
                    ));
                }
                if ledger.nfts_by_id.contains_key(&nft.nft_id) {
                    return Err((
                        "duplicate_nft",
                        format!("nft `{}` already exists", nft.nft_id),
                    ));
                }
                // Unsolicited permanent-lock spam guard (Pillar 4):
                if operation.owner != operation.issuer
                    && (operation.collection_flags & NFT_COLLECTION_FLAG_BURN_LOCKED != 0)
                    && ((operation.collection_flags & NFT_COLLECTION_FLAG_TRANSFER_LOCKED != 0)
                        || (operation.flags & NFT_FLAG_TRANSFERABLE == 0))
                {
                    return Err((
                        "nft_unsolicited_permanent_lock_forbidden",
                        "cannot mint a burn-locked and non-transferable NFT to another account"
                            .to_string(),
                    ));
                }
                if operation.owner != operation.issuer {
                    return Err(("nft_mint_requires_consent", "mint to issuer then obtain acceptance of an offer".into()));
                }
                let policy_key = postfiat_types::nft_collection_policy_key(
                    &nft.issuer,
                    &nft.collection_id,
                );
                if let Some(existing) = ledger.nft_collection_policies.get(&policy_key) {
                    if existing.collection_flags != nft.collection_flags {
                        return Err((
                            "nft_collection_policy_mismatch",
                            format!(
                                "nft collection `{}` for issuer `{}` already uses collection_flags {}",
                                nft.collection_id, nft.issuer, existing.collection_flags
                            ),
                        ));
                    }
                } else {
                    ledger.nft_collection_policies.insert(
                        policy_key,
                        postfiat_types::NftCollectionPolicyV1 {
                            issuer: nft.issuer.clone(),
                            collection_id: nft.collection_id.clone(),
                            collection_flags: nft.collection_flags,
                            first_minted_height: block_height,
                        },
                    );
                }
                let id = nft.nft_id.clone();
                ledger.nfts_by_id.insert(id.clone(), nft);
                ledger.used_nft_serials.insert(id, block_height);
                return Ok(());
            }
            if ledger.nft(&nft.nft_id).is_some() {
                return Err((
                    "duplicate_nft",
                    format!("nft `{}` already exists", nft.nft_id),
                ));
            }
            if let Some(existing) = ledger.nfts.iter().find(|existing| {
                existing.issuer == nft.issuer && existing.collection_id == nft.collection_id
            }) {
                if existing.collection_flags != nft.collection_flags {
                    return Err((
                        "nft_collection_policy_mismatch",
                        format!(
                            "nft collection `{}` for issuer `{}` already uses collection_flags {}",
                            nft.collection_id, nft.issuer, existing.collection_flags
                        ),
                    ));
                }
            }
            ledger.nfts.push(nft);
            Ok(())
        }
        NftTransactionOperation::NftTransfer(operation) => {
            if transaction.unsigned.transaction_kind != NFT_TRANSFER_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nft_transfer transaction kind mismatch".to_string(),
                ));
            }
            if ledger.account(&operation.to).is_none() {
                return Err((
                    "missing_recipient",
                    format!("nft recipient `{}` does not exist", operation.to),
                ));
            }
            let nft_snapshot = ledger.nft(&operation.nft_id).cloned().ok_or_else(|| {
                (
                    "missing_nft",
                    format!("nft `{}` does not exist", operation.nft_id),
                )
            })?;
            if nft_snapshot.burned {
                return Err(("nft_burned", "nft is burned".to_string()));
            }
            if nft_snapshot.owner != operation.from {
                return Err((
                    "nft_owner_mismatch",
                    "nft_transfer from does not match current owner".to_string(),
                ));
            }
            if nft_snapshot.flags & NFT_FLAG_TRANSFERABLE == 0 {
                return Err((
                    "nft_not_transferable",
                    "nft does not allow owner transfer".to_string(),
                ));
            }
            if nft_snapshot.collection_flags & NFT_COLLECTION_FLAG_TRANSFER_LOCKED != 0 {
                return Err((
                    "nft_collection_transfer_locked",
                    "nft collection policy does not allow owner transfer".to_string(),
                ));
            }
            let (issuer, issuer_transfer_fee) = nft_transfer_issuer_fee_terms(ledger, operation)?;
            if operation.issuer_transfer_fee != issuer_transfer_fee {
                return Err((
                    "nft_issuer_transfer_fee_mismatch",
                    format!("nft_transfer issuer_transfer_fee must be {issuer_transfer_fee}"),
                ));
            }
            if !operation.issuer.is_empty() && operation.issuer != issuer {
                return Err((
                    "nft_issuer_mismatch",
                    "nft_transfer issuer does not match nft issuer".to_string(),
                ));
            }
            if issuer_transfer_fee != 0 && operation.issuer.is_empty() {
                return Err((
                    "nft_issuer_missing",
                    "nft_transfer with issuer_transfer_fee must include issuer".to_string(),
                ));
            }
            if issuer_transfer_fee != 0 {
                let Some(source) = ledger.account(&operation.from) else {
                    return Err((
                        "missing_sender",
                        format!("nft transfer source `{}` does not exist", operation.from),
                    ));
                };
                if source.balance < issuer_transfer_fee {
                    return Err((
                        "insufficient_funds",
                        "source balance is too low for nft issuer transfer fee".to_string(),
                    ));
                }
                let source_after_issuer_fee = source.balance - issuer_transfer_fee;
                if let Some(message) =
                    account_reserve_violation(&operation.from, source_after_issuer_fee)
                {
                    return Err(("below_account_reserve", message));
                }
                if ledger.account(&issuer).is_none() {
                    return Err((
                        "missing_issuer",
                        format!("nft issuer `{issuer}` does not exist"),
                    ));
                }
                let Some(source) = ledger.account_mut(&operation.from) else {
                    return Err((
                        "missing_sender",
                        format!("nft transfer source `{}` does not exist", operation.from),
                    ));
                };
                source.balance = source_after_issuer_fee;
                let Some(issuer_account) = ledger.account_mut(&issuer) else {
                    return Err((
                        "missing_issuer",
                        format!("nft issuer `{issuer}` does not exist"),
                    ));
                };
                issuer_account.balance = issuer_account
                    .balance
                    .checked_add(issuer_transfer_fee)
                    .ok_or_else(|| {
                        (
                            "nft_issuer_transfer_fee_overflow",
                            "issuer balance overflow while applying nft issuer transfer fee"
                                .to_string(),
                        )
                    })?;
            }
            let nft_mut = ledger.nft_mut(&operation.nft_id).ok_or_else(|| {
                (
                    "missing_nft",
                    format!("nft `{}` does not exist", operation.nft_id),
                )
            })?;
            if scaling_active && nft_mut.collection_flags & NFT_COLLECTION_FLAG_BURN_LOCKED != 0 {
                return Err(("nft_transfer_requires_consent", "burn locked NFTs require DvP acceptance".into()));
            }
            nft_mut.offers.clear();
            nft_mut.owner = operation.to.clone();
            Ok(())
        }
        NftTransactionOperation::NftBurn(operation) => {
            if transaction.unsigned.transaction_kind != NFT_BURN_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nft_burn transaction kind mismatch".to_string(),
                ));
            }
            if !operation.issuer.is_empty() && !scaling_active {
                return Err((
                    "nft_issuer_burn_not_active",
                    format!(
                        "issuer-initiated nft_burn is not active at block height {block_height}"
                    ),
                ));
            }
            let nft = ledger.nft_mut(&operation.nft_id).ok_or_else(|| {
                (
                    "missing_nft",
                    format!("nft `{}` does not exist", operation.nft_id),
                )
            })?;
            if nft.burned {
                return Err(("nft_burned", "nft is already burned".to_string()));
            }
            let burn_locked = nft.collection_flags & NFT_COLLECTION_FLAG_BURN_LOCKED != 0;
            let owner_mismatch = nft.owner != operation.owner;
            // Before NFT scaling, keep main's order (owner before burn lock) so
            // pre-activation receipts stay byte-identical.
            if owner_mismatch && !scaling_active {
                return Err((
                    "nft_owner_mismatch",
                    "nft_burn owner does not match current owner".to_string(),
                ));
            }
            if burn_locked {
                return Err((
                    "nft_collection_burn_locked",
                    "nft collection policy does not allow burn".to_string(),
                ));
            }
            if owner_mismatch {
                return Err((
                    "nft_owner_mismatch",
                    "nft_burn owner does not match current owner".to_string(),
                ));
            }
            if !operation.issuer.is_empty() {
                if nft.issuer != operation.issuer {
                    return Err((
                        "nft_issuer_mismatch",
                        "nft_burn issuer does not match nft issuer".to_string(),
                    ));
                }
                if nft.flags & postfiat_types::NFT_FLAG_ISSUER_BURNABLE == 0 {
                    return Err((
                        "nft_not_issuer_burnable",
                        "nft does not enable NFT_FLAG_ISSUER_BURNABLE".to_string(),
                    ));
                }
            }
            if scaling_active {
                ledger.nfts_by_id.remove(&operation.nft_id);
            } else {
                nft.burned = true;
            }
            Ok(())
        }
    }
}

fn apply_escrow_operation(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    transaction: &SignedEscrowTransaction,
    block_height: u64,
    compatibility: AssetExecutionCompatibility,
) -> Result<(), (&'static str, String)> {
    let gate_active = compatibility.asset_gate_v1_active(block_height);
    let activation_height = genesis
        .escrow_security_v2_activation_height
        .or(compatibility.escrow_security_v2_activation_height);
    let security_v2_at =
        |height: u64| activation_height.is_some_and(|activation| height >= activation);
    match &transaction.unsigned.operation {
        EscrowTransactionOperation::EscrowCreate(operation) => {
            if transaction.unsigned.transaction_kind != ESCROW_CREATE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "escrow_create transaction kind mismatch".to_string(),
                ));
            }
            if security_v2_at(block_height) && !operation.condition.is_empty() {
                postfiat_types::validate_escrow_condition_digest(&operation.condition)
                    .map_err(|error| ("bad_escrow_condition", error))?;
            }
            let intent = transaction.account_intent();
            let escrow_id = match &intent {
                Some(intent) => intent.object_id(b"postfiat.escrow.v2"),
                None => escrow_id(&genesis.chain_id, &operation.owner, transaction.unsigned.sequence),
            }
            .map_err(|error| ("bad_escrow_id", error))?;
            if ledger.escrow(&escrow_id).is_some() {
                return Err((
                    "duplicate_escrow",
                    format!("escrow `{escrow_id}` already exists"),
                ));
            }
            if operation.asset_id == NATIVE_PFT_ESCROW_ASSET_ID {
                let owner = ledger.account_mut(&operation.owner).ok_or_else(|| {
                    (
                        "missing_owner",
                        format!("escrow owner `{}` does not exist", operation.owner),
                    )
                })?;
                if owner.balance < operation.amount {
                    return Err((
                        "insufficient_funds",
                        "escrow owner balance is too low for locked amount".to_string(),
                    ));
                }
                let owner_after_lock = owner.balance - operation.amount;
                if let Some(message) = account_reserve_violation(&operation.owner, owner_after_lock)
                {
                    return Err(("below_account_reserve", message));
                }
                owner.balance = owner_after_lock;
            } else {
                lock_issued_asset_for_escrow(ledger, operation, block_height, gate_active)?;
            }
            let mut escrow = Escrow::new(
                &genesis.chain_id,
                operation.owner.clone(),
                transaction.unsigned.sequence,
                operation.recipient.clone(),
                operation.asset_id.clone(),
                operation.amount,
                transaction.unsigned.fee,
                operation.condition.clone(),
                operation.finish_after,
                operation.cancel_after,
                block_height,
            )
            .map_err(|error| ("bad_escrow", error))?;
            escrow.creation_intent = intent;
            escrow.escrow_id = escrow_id;
            ledger.escrows.push(escrow);
            if gate_active && operation.asset_id != NATIVE_PFT_ESCROW_ASSET_ID {
                auto_prune_empty_implicit_trustline(ledger, &operation.owner, &operation.asset_id)?;
            }
            Ok(())
        }
        EscrowTransactionOperation::EscrowFinish(operation) => {
            if transaction.unsigned.transaction_kind != ESCROW_FINISH_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "escrow_finish transaction kind mismatch".to_string(),
                ));
            }
            let escrow_index = escrow_index(ledger, &operation.escrow_id).ok_or_else(|| {
                (
                    "missing_escrow",
                    format!("escrow `{}` does not exist", operation.escrow_id),
                )
            })?;
            let escrow = ledger.escrows[escrow_index].clone();
            if escrow.owner != operation.owner || escrow.recipient != operation.recipient {
                return Err((
                    "escrow_party_mismatch",
                    "escrow_finish owner or recipient does not match escrow".to_string(),
                ));
            }
            if escrow.state != ESCROW_STATE_OPEN {
                return Err((
                    "escrow_not_open",
                    "escrow is not open for finish".to_string(),
                ));
            }
            if escrow.finish_after != 0 && block_height < escrow.finish_after {
                return Err((
                    "escrow_finish_too_early",
                    format!("escrow cannot finish before height {}", escrow.finish_after),
                ));
            }
            if security_v2_at(block_height)
                && escrow.cancel_after != 0
                && block_height >= escrow.cancel_after
            {
                return Err((
                    "escrow_expired",
                    format!("escrow expired at height {}", escrow.cancel_after),
                ));
            }
            if !escrow.condition.is_empty() {
                // The creation block fixes the condition format for the lifetime of the escrow.
                let satisfied = if security_v2_at(escrow.created_height) {
                    !operation.fulfillment.is_empty()
                        && postfiat_types::escrow_condition_hash(&operation.fulfillment)
                            .is_ok_and(|digest| digest == escrow.condition)
                } else {
                    operation.fulfillment == escrow.condition
                };
                if !satisfied {
                    return Err((
                        "escrow_condition_unsatisfied",
                        "escrow fulfillment does not satisfy condition".to_string(),
                    ));
                }
            }
            if escrow.asset_id == NATIVE_PFT_ESCROW_ASSET_ID {
                let recipient_base = ledger
                    .account(&escrow.recipient)
                    .map(|account| account.balance)
                    .unwrap_or_default();
                let recipient_after_credit =
                    recipient_base.checked_add(escrow.amount).ok_or_else(|| {
                        (
                            "balance_overflow",
                            "escrow recipient balance would overflow".to_string(),
                        )
                    })?;
                if let Some(message) =
                    account_reserve_violation(&escrow.recipient, recipient_after_credit)
                {
                    return Err(("below_account_reserve", message));
                }
                let recipient = ledger.ensure_account(&escrow.recipient);
                recipient.balance = recipient_after_credit;
            } else {
                release_issued_asset_escrow_to_recipient(ledger, &escrow, block_height, gate_active)?;
            }
            ledger.escrows[escrow_index].state = ESCROW_STATE_FINISHED.to_string();
            Ok(())
        }
        EscrowTransactionOperation::EscrowCancel(operation) => {
            if transaction.unsigned.transaction_kind != ESCROW_CANCEL_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "escrow_cancel transaction kind mismatch".to_string(),
                ));
            }
            let escrow_index = escrow_index(ledger, &operation.escrow_id).ok_or_else(|| {
                (
                    "missing_escrow",
                    format!("escrow `{}` does not exist", operation.escrow_id),
                )
            })?;
            let escrow = ledger.escrows[escrow_index].clone();
            if escrow.owner != operation.owner {
                return Err((
                    "escrow_owner_mismatch",
                    "escrow_cancel owner does not match escrow".to_string(),
                ));
            }
            if escrow.state != ESCROW_STATE_OPEN {
                return Err((
                    "escrow_not_open",
                    "escrow is not open for cancel".to_string(),
                ));
            }
            if escrow.cancel_after == 0 {
                return Err((
                    "escrow_cancel_unavailable",
                    "escrow has no cancel_after height".to_string(),
                ));
            }
            if block_height < escrow.cancel_after {
                return Err((
                    "escrow_cancel_too_early",
                    format!("escrow cannot cancel before height {}", escrow.cancel_after),
                ));
            }
            if escrow.asset_id == NATIVE_PFT_ESCROW_ASSET_ID {
                let owner_base = ledger
                    .account(&escrow.owner)
                    .map(|account| account.balance)
                    .unwrap_or_default();
                let owner_after_credit =
                    owner_base.checked_add(escrow.amount).ok_or_else(|| {
                        (
                            "balance_overflow",
                            "escrow owner balance would overflow".to_string(),
                        )
                    })?;
                let owner = ledger.ensure_account(&escrow.owner);
                owner.balance = owner_after_credit;
            } else {
                refund_issued_asset_escrow_to_owner(ledger, &escrow, block_height, gate_active)?;
            }
            ledger.escrows[escrow_index].state = ESCROW_STATE_CANCELED.to_string();
            Ok(())
        }
    }
}

fn lock_issued_asset_for_escrow(
    ledger: &mut LedgerState,
    operation: &EscrowCreateOperation,
    block_height: u64,
    gate_active: bool,
) -> Result<(), (&'static str, String)> {
    let asset = ledger
        .asset_definition(&operation.asset_id)
        .cloned()
        .ok_or_else(|| {
            (
                "missing_asset",
                format!("asset `{}` does not exist", operation.asset_id),
            )
        })?;
    if operation.owner == asset.issuer || operation.recipient == asset.issuer {
        return Err((
            "unsupported_issued_escrow_party",
            "issued-asset escrow requires owner and recipient holder trustlines".to_string(),
        ));
    }

    if gate_active {
        match asset_gate(
            ledger,
            &asset,
            Some(&operation.owner),
            Some(&operation.recipient),
            AssetMovementOpKind::EscrowCreate,
            block_height,
        ) {
            AssetGateOutcome::Allow => {}
            AssetGateOutcome::AllowReturnOnly => {
                return Err((
                    "asset_gate_sender_ineligible",
                    "escrow create is not a return-only exit".to_string(),
                ));
            }
            AssetGateOutcome::RouteToHold { reason_code } => {
                return Err((
                    reason_code,
                    "escrow create rejected by asset_gate".to_string(),
                ));
            }
            AssetGateOutcome::Reject { code, message } => return Err((code, message)),
        }
    }

    let owner_index =
        trustline_index(ledger, &operation.owner, &operation.asset_id).ok_or_else(|| {
            (
                "missing_trustline",
                "issued-asset escrow owner has no trustline for asset".to_string(),
            )
        })?;
    let recipient_index = trustline_index(ledger, &operation.recipient, &operation.asset_id)
        .ok_or_else(|| {
            (
                "missing_trustline",
                "issued-asset escrow recipient has no trustline for asset".to_string(),
            )
        })?;

    if !gate_active {
        ensure_line_can_move(&asset, &ledger.trustlines[owner_index])?;
        ensure_line_can_move(&asset, &ledger.trustlines[recipient_index])?;
    }

    if ledger.trustlines[owner_index].balance < operation.amount {
        return Err((
            "insufficient_issued_balance",
            "issued-asset escrow amount exceeds owner trustline balance".to_string(),
        ));
    }

    let recipient_reserved = issued_asset_reserved_total_for_account(
        ledger,
        &operation.recipient,
        &operation.asset_id,
        None,
        None,
    )?;
    let recipient_required = ledger.trustlines[recipient_index]
        .balance
        .checked_add(recipient_reserved)
        .and_then(|balance| balance.checked_add(operation.amount))
        .ok_or_else(|| {
            (
                "issued_balance_overflow",
                "recipient issued-asset escrow balance would overflow".to_string(),
            )
        })?;
    if recipient_required > ledger.trustlines[recipient_index].limit {
        return Err((
            "trustline_limit_exceeded",
            "issued-asset escrow exceeds recipient trustline limit".to_string(),
        ));
    }

    ledger.trustlines[owner_index].balance -= operation.amount;
    Ok(())
}

fn release_issued_asset_escrow_to_recipient(
    ledger: &mut LedgerState,
    escrow: &Escrow,
    block_height: u64,
    gate_active: bool,
) -> Result<(), (&'static str, String)> {
    let asset = ledger
        .asset_definition(&escrow.asset_id)
        .cloned()
        .ok_or_else(|| {
            (
                "missing_asset",
                format!("asset `{}` does not exist", escrow.asset_id),
            )
        })?;
    if gate_active {
        match asset_gate(
            ledger,
            &asset,
            Some(&escrow.owner),
            Some(&escrow.recipient),
            AssetMovementOpKind::EscrowFinish,
            block_height,
        ) {
            AssetGateOutcome::Allow => {}
            AssetGateOutcome::AllowReturnOnly => {
                return Err((
                    "asset_gate_sender_ineligible",
                    "escrow finish is not a return-only exit".to_string(),
                ));
            }
            AssetGateOutcome::RouteToHold { reason_code } => {
                return Err((
                    reason_code,
                    "escrow finish rejected by asset_gate".to_string(),
                ));
            }
            AssetGateOutcome::Reject { code, message } => return Err((code, message)),
        }
    }
    let recipient_index =
        trustline_index(ledger, &escrow.recipient, &escrow.asset_id).ok_or_else(|| {
            (
                "missing_trustline",
                "issued-asset escrow recipient has no trustline for asset".to_string(),
            )
        })?;
    if !gate_active {
        ensure_line_can_move(&asset, &ledger.trustlines[recipient_index])?;
    }

    let recipient_after = ledger.trustlines[recipient_index]
        .balance
        .checked_add(escrow.amount)
        .ok_or_else(|| {
            (
                "issued_balance_overflow",
                "recipient issued-asset escrow balance would overflow".to_string(),
            )
        })?;
    let reserved_after_finish = issued_asset_reserved_total_for_account(
        ledger,
        &escrow.recipient,
        &escrow.asset_id,
        Some(&escrow.escrow_id),
        None,
    )?;
    let required_limit = recipient_after
        .checked_add(reserved_after_finish)
        .ok_or_else(|| {
            (
                "issued_balance_overflow",
                "recipient issued-asset escrow reservations would overflow".to_string(),
            )
        })?;
    if required_limit > ledger.trustlines[recipient_index].limit {
        return Err((
            "trustline_limit_exceeded",
            "issued-asset escrow finish exceeds recipient trustline limit".to_string(),
        ));
    }

    b23_facility_transfer_offer_inventory(ledger, &escrow.asset_id, &escrow.owner, &escrow.recipient, escrow.amount)?;
    ledger.trustlines[recipient_index].balance = recipient_after;
    Ok(())
}

fn refund_issued_asset_escrow_to_owner(
    ledger: &mut LedgerState,
    escrow: &Escrow,
    block_height: u64,
    gate_active: bool,
) -> Result<(), (&'static str, String)> {
    let asset = ledger
        .asset_definition(&escrow.asset_id)
        .cloned()
        .ok_or_else(|| {
            (
                "missing_asset",
                format!("asset `{}` does not exist", escrow.asset_id),
            )
        })?;
    if gate_active {
        // Self-unlock refund never strands funds (`EscrowCancelRefund` always returns `Allow`).
        let _ = asset_gate(
            ledger,
            &asset,
            Some(&escrow.owner),
            Some(&escrow.owner),
            AssetMovementOpKind::EscrowCancelRefund,
            block_height,
        );
        let owner_index = issued_asset_credit_recipient_line_index_gated(
            ledger,
            &asset,
            &escrow.owner,
            escrow.amount,
            "escrow cancel refund",
        )?;
        let owner_after = ledger.trustlines[owner_index]
            .balance
            .checked_add(escrow.amount)
            .ok_or_else(|| {
                (
                    "issued_balance_overflow",
                    "owner issued-asset escrow refund would overflow".to_string(),
                )
            })?;
        let reserved_after_cancel = issued_asset_reserved_total_for_account(
            ledger,
            &escrow.owner,
            &escrow.asset_id,
            Some(&escrow.escrow_id),
            None,
        )?;
        let required_limit = owner_after
            .checked_add(reserved_after_cancel)
            .ok_or_else(|| {
                (
                    "issued_balance_overflow",
                    "owner issued-asset escrow reservations would overflow".to_string(),
                )
            })?;
        apply_prepared_issued_asset_credit(ledger, owner_index, owner_after, required_limit);
        return Ok(());
    }
    let owner_index =
        trustline_index(ledger, &escrow.owner, &escrow.asset_id).ok_or_else(|| {
            (
                "missing_trustline",
                "issued-asset escrow owner has no trustline for asset".to_string(),
            )
        })?;
    ensure_line_can_move(&asset, &ledger.trustlines[owner_index])?;

    let owner_after = ledger.trustlines[owner_index]
        .balance
        .checked_add(escrow.amount)
        .ok_or_else(|| {
            (
                "issued_balance_overflow",
                "owner issued-asset escrow refund would overflow".to_string(),
            )
        })?;
    let reserved_after_cancel = issued_asset_reserved_total_for_account(
        ledger,
        &escrow.owner,
        &escrow.asset_id,
        Some(&escrow.escrow_id),
        None,
    )?;
    let required_limit = owner_after
        .checked_add(reserved_after_cancel)
        .ok_or_else(|| {
            (
                "issued_balance_overflow",
                "owner issued-asset escrow reservations would overflow".to_string(),
            )
        })?;
    if required_limit > ledger.trustlines[owner_index].limit {
        return Err((
            "trustline_limit_exceeded",
            "issued-asset escrow cancel exceeds owner trustline limit".to_string(),
        ));
    }

    ledger.trustlines[owner_index].balance = owner_after;
    Ok(())
}

/// Standalone callers do not borrow a governance snapshot.
pub type AssetExecutionCompatibility = AssetExecutionRules<'static>;

/// Admission caches own the committed records underlying the borrowed rules.
pub type AssetExecutionCacheKey = (
    AssetExecutionCompatibility,
    Vec<postfiat_types::GovernanceAmendmentActivationRecord>,
    Vec<(String, u32)>,
);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetExecutionRules<'g> {
    bridge_governance: Option<&'g postfiat_types::GovernanceState>,
    root_accounts_active: bool,
    deposit_account_hash: Option<postfiat_types::root_accounts::ChainHash>,
    account_window_blocks: u64,
    pub allow_legacy_nav_subscription_source_root: bool,
    pub allow_legacy_cash_omitted_sp1_verified_net_assets: bool,
    pub emit_legacy_domainless_withdrawal_packet: bool,
    pub reject_legacy_domainless_withdrawal_packet_state: bool,
    pub allow_unverified_pftl_uniswap_bridge_replay: bool,
    pub allow_incremental_age_release_replay: bool,
    pub allow_legacy_pftl_uniswap_disabled_live_value_replay: bool,
    pub allow_legacy_non_nav_spread_supply_omission: bool,
    /// Archive-only: pre-family reserve accounting. Never selected for new execution.
    pub allow_legacy_base_only_vault_reserve_supply: bool,
    pub bridge_verification_activation_height: Option<u64>,
    pub orchard_aware_bridge_claim_activation_height: Option<u64>,
    pub(crate) solana_exit_open_height: Option<u64>,
    pub(crate) solana_exit_heights: Option<(u64, u64)>,
    /// Smallest Solana exit burn; the governed value or the default.
    pub(crate) solana_exit_min_atoms: u64,
    pub pfusdc_source_series_activation_height: Option<u64>,
    pub atomic_swap_activation_height: Option<u64>,
    pub atomic_swap_paused: bool,
    pub yolo_target_activation_height: Option<u64>,
    /// Height from which destination address fields must be canonical PFTL
    /// addresses. `None` keeps historical behavior.
    pub recipient_format_activation_height: Option<u64>,
    /// Governance `rejected_tx_fee_activation_height`. Set only for execution
    /// of certified transparent blocks (live and archive replay); every
    /// constructor leaves it `None`, so mempool, RPC and shielded dry runs
    /// never mutate a scratch ledger for a rejected transaction.
    pub rejected_tx_fee_activation_height: Option<u64>,
    /// Governance `require_memo_activation_height`.
    pub require_memo_activation_height: Option<u64>,
    /// Governance `asset_orchard_pricing_enforcement_activation_height`.
    pub asset_orchard_pricing_enforcement_activation_height: Option<u64>,
    /// Governance `asset_orchard_pricing_max_nav_age_blocks`; `None` uses the
    /// NAV proof profile's `max_epoch_gap_blocks`.
    pub asset_orchard_pricing_max_nav_age_blocks: Option<u64>,
    /// The governed release cap of each genesis external lane.
    pub external_lane_release_caps: postfiat_types::ExternalLaneReleaseCaps,
    /// The governed committee of each genesis external lane.
    pub external_lane_committees: postfiat_types::ExternalLaneCommittees,
    /// Which of the two the caller supplied from governance: readable and
    /// settable only inside this crate, through the two builders.
    pub(crate) external_lane_governed: ExternalLaneGovernedInputs,
    /// Height from which block headers carry the external-lane export root, so
    /// an accepted export is provable; before it `external_lane_export_v1` is
    /// refused. `None` refuses every export.
    pub external_lane_export_root_activation_height: Option<u64>,
    /// Train A governance activation heights (`activation_height.is_some_and(|a| a > 0 && h >= a)`).
    pub fee_schedule_v1_activation_height: Option<u64>,
    pub fee_schedule_v2_activation_height: Option<u64>,
    pub fastpay_pruning_v1_activation_height: Option<u64>,
    pub fastpay_fee_v1_activation_height: Option<u64>,
    pub nft_scaling_v1_activation_height: Option<u64>,
    pub asset_gate_v1_activation_height: Option<u64>,
    pub dex_fill_budget_v1_activation_height: Option<u64>,
    pub dex_limit_price_v1_activation_height: Option<u64>,
    /// Governance `orchard_deposit_binding_v1_activation_height`. `None` keeps
    /// the historical unbound Orchard deposit and ingress-burn rules for replay.
    pub orchard_deposit_binding_v1_activation_height: Option<u64>,
    /// Governance `navcoin_vault_safety_v1_activation_height`. `None` keeps
    /// the historical rounding and B23 mint rules for replay.
    pub navcoin_vault_safety_v1_activation_height: Option<u64>,
    /// Governance `vault_bridge_deposit_liveness_v1_activation_height`. `None`
    /// keeps the historical deposit-proposal rules.
    pub vault_bridge_deposit_liveness_v1_activation_height: Option<u64>,
    pub arbitrum_bridge_retirement_v1_activation_height: Option<u64>,
    pub pfusdc_arc_recovery_v1_activation_height: Option<u64>,
    pub bridge_exit_root_activation_height: Option<u64>,
    /// Governance `orchard_ingress_binding_v1_activation_height`. `None` keeps
    /// historical ingress v2 and disclosed-egress rules for replay.
    pub orchard_ingress_binding_v1_activation_height: Option<u64>,
    /// Governance `asset_orchard_sound_circuits_v1_activation_height`. `None`
    /// keeps the prior live `v4`/`v2` circuits for byte-identical replay; from
    /// this height live paths require the sound `v5`/`v3` circuits and refuse
    /// prior circuit IDs with named replay-only codes.
    pub asset_orchard_sound_circuits_v1_activation_height: Option<u64>,
    /// Refuse owned deposits when no FastPay committee admits orders now or later.
    pub fastpay_committee_rules_v1_activation_height: Option<u64>,
    /// FastPay recovery v2 (`fastpay_recovery_v2_activation_height`, genesis
    /// first, else governance). `None` keeps the historical recovery rules.
    pub fastpay_recovery_v2_activation_height: Option<u64>,
    pub fastpay_redemption_v1_activation_height: Option<u64>,
    /// Genesis `fastpay_compact_recovery_activation_height` (root-key
    /// profile only), set by `with_account_profile`. `None` keeps the caps
    /// of 7 and 16 and the tag 6/7 filings.
    pub fastpay_compact_recovery_activation_height: Option<u64>,
    pub fastpay_require_input_commitment: bool,
    /// Escrow v2 enforces hash conditions at creation and expiry at finish.
    pub escrow_security_v2_activation_height: Option<u64>,
    /// Solana bridge epoch-history pruning and `MAX_EPOCH_LAG` enforcement.
    pub solana_epoch_history_bounds_v1_activation_height: Option<u64>,
    /// NAVCoin strict valuation-unit scaling (`usdc`/`micro_usd` fixed at `10^6`,
    /// rejecting unknown/overflowing valuation units instead of 1:1 fallback).
    pub navcoin_valuation_scale_v1_activation_height: Option<u64>,
    pub bridge_quorum_policy_v2_activation_height: Option<u64>,
    pub bridge_cancel_v2_activation_height: Option<u64>,
    pub navcoin_overlay_guardrails_v1_activation_height: Option<u64>,
}

/// Which external-lane inputs of an [`AssetExecutionCompatibility`] came
/// from governance, each set only by its own builder. Every constructor
/// starts with neither: their caps and committees are the genesis ones,
/// which a committed zero-cap amendment or committee move no longer is. An
/// export needs the caps; a verified release needs the caps and the
/// committees; otherwise it fails closed instead of applying. In memory
/// only: it is never serialized or hashed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExternalLaneGovernedInputs {
    /// Set by [`AssetExecutionCompatibility::with_external_lane_release_caps`].
    pub(crate) caps: bool,
    /// Set by [`AssetExecutionCompatibility::with_external_lane_committees`].
    pub(crate) committees: bool,
}

impl ExternalLaneGovernedInputs {
    pub const NONE: Self = Self {
        caps: false,
        committees: false,
    };
}

impl<'g> AssetExecutionRules<'g> {
    /// Both DEX grids and bridge quorums use the same committed snapshot.
    pub fn with_governance_bindings<'a>(
        self,
        governance: &'a postfiat_types::GovernanceState,
    ) -> AssetExecutionRules<'a> {
        self.with_bridge_quorum_bindings(governance)
    }

    pub fn with_bridge_quorum_bindings<'a>(
        self,
        governance: &'a postfiat_types::GovernanceState,
    ) -> AssetExecutionRules<'a> {
        AssetExecutionRules {
            bridge_governance: Some(governance),
            ..self
        }
    }

    pub fn without_bridge_bindings(self) -> AssetExecutionCompatibility {
        AssetExecutionRules {
            bridge_governance: None,
            ..self
        }
    }

    pub fn cache_key(self) -> AssetExecutionCacheKey {
        let records = self.bridge_governance
            .into_iter()
            .flat_map(|g| g.bridge_quorum_bindings())
            .map(|(_, record)| record.clone())
            .collect();
        let grids = self.bridge_governance.into_iter()
            .flat_map(|g| &g.amendments)
            .filter(|am| am.kind.starts_with(postfiat_types::DEX_GRID_PREFIX))
            .map(|am| (am.kind.clone(), am.value))
            .collect();
        (self.without_bridge_bindings(), records, grids)
    }

    pub fn with_account_profile(mut self, genesis: &Genesis) -> Self {
        self.root_accounts_active = genesis.root_account_hash.is_some();
        self = self.with_fee_schedule_v1_genesis(genesis);
        self.fastpay_pruning_v1_activation_height = genesis.fastpay_pruning_v1_activation_height
            .or(self.fastpay_pruning_v1_activation_height);
        self.deposit_account_hash = genesis.root_account_hash;
        self.account_window_blocks = genesis.account_window_blocks.map_or(100, |w| w.get());
        self.fastpay_require_input_commitment = genesis.fastpay_require_input_commitment;
        self.fastpay_compact_recovery_activation_height = genesis
            .root_account_hash
            .and(genesis.fastpay_compact_recovery_activation_height);
        self
    }

    /// The FastPay profile rules at `block_height`; the same rule as
    /// `Genesis::fastpay_profile_rules_at`.
    pub fn fastpay_profile_rules(&self, block_height: u64) -> postfiat_types::FastPayProfileRules {
        postfiat_types::FastPayProfileRules::at(
            self.fastpay_compact_recovery_activation_height,
            block_height,
        )
        .with_input_commitment(self.fastpay_require_input_commitment)
    }

    pub const fn with_external_lane_committees(
        mut self,
        committees: postfiat_types::ExternalLaneCommittees,
    ) -> Self {
        self.external_lane_committees = committees;
        self.external_lane_governed.committees = true;
        self
    }

    pub const fn with_external_lane_release_caps(
        mut self,
        caps: postfiat_types::ExternalLaneReleaseCaps,
    ) -> Self {
        self.external_lane_release_caps = caps;
        self.external_lane_governed.caps = true;
        self
    }

    pub const fn with_yolo_target_activation_height(mut self, height: Option<u64>) -> Self {
        self.yolo_target_activation_height = height;
        self
    }

    pub const fn strict() -> Self {
        Self {
            root_accounts_active: false,
            deposit_account_hash: None,
            account_window_blocks: 100,
            allow_legacy_nav_subscription_source_root: false,
            allow_legacy_cash_omitted_sp1_verified_net_assets: false,
            emit_legacy_domainless_withdrawal_packet: false,
            reject_legacy_domainless_withdrawal_packet_state: false,
            allow_unverified_pftl_uniswap_bridge_replay: false,
            allow_incremental_age_release_replay: false,
            allow_legacy_pftl_uniswap_disabled_live_value_replay: false,
            allow_legacy_non_nav_spread_supply_omission: false,
            allow_legacy_base_only_vault_reserve_supply: false,
            bridge_verification_activation_height: Some(0),
            orchard_aware_bridge_claim_activation_height: Some(0),
            solana_exit_heights: None,
            solana_exit_open_height: None,
            solana_exit_min_atoms: postfiat_types::solana_exit::DEFAULT_MIN_WITHDRAWAL_ATOMS,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: Some(0),
            atomic_swap_paused: false,
            yolo_target_activation_height: None,
            recipient_format_activation_height: None,
            rejected_tx_fee_activation_height: None,
            require_memo_activation_height: None,
            asset_orchard_pricing_enforcement_activation_height: None,
            asset_orchard_pricing_max_nav_age_blocks: None,
            external_lane_release_caps: postfiat_types::ExternalLaneReleaseCaps::genesis(),
            external_lane_committees: postfiat_types::ExternalLaneCommittees::genesis(),
            external_lane_governed: ExternalLaneGovernedInputs::NONE,
            external_lane_export_root_activation_height: None,
            fee_schedule_v1_activation_height: None,
            fee_schedule_v2_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            fastpay_fee_v1_activation_height: None,
            nft_scaling_v1_activation_height: None,
            asset_gate_v1_activation_height: None,
            dex_fill_budget_v1_activation_height: None,
            dex_limit_price_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            navcoin_vault_safety_v1_activation_height: None,
            vault_bridge_deposit_liveness_v1_activation_height: None,
            arbitrum_bridge_retirement_v1_activation_height: None,
            pfusdc_arc_recovery_v1_activation_height: None,
            bridge_exit_root_activation_height: None,
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            fastpay_committee_rules_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_redemption_v1_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_governance: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
        }
    }

    pub const fn wan_devnet_legacy_replay() -> Self {
        Self {
            root_accounts_active: false,
            deposit_account_hash: None,
            account_window_blocks: 100,
            allow_legacy_nav_subscription_source_root: true,
            allow_legacy_cash_omitted_sp1_verified_net_assets: true,
            emit_legacy_domainless_withdrawal_packet: true,
            reject_legacy_domainless_withdrawal_packet_state: false,
            allow_unverified_pftl_uniswap_bridge_replay: true,
            allow_incremental_age_release_replay: false,
            allow_legacy_pftl_uniswap_disabled_live_value_replay: false,
            allow_legacy_non_nav_spread_supply_omission: false,
            allow_legacy_base_only_vault_reserve_supply: false,
            bridge_verification_activation_height: Some(0),
            orchard_aware_bridge_claim_activation_height: Some(0),
            solana_exit_heights: None,
            solana_exit_open_height: None,
            solana_exit_min_atoms: postfiat_types::solana_exit::DEFAULT_MIN_WITHDRAWAL_ATOMS,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: None,
            atomic_swap_paused: false,
            yolo_target_activation_height: None,
            recipient_format_activation_height: None,
            rejected_tx_fee_activation_height: None,
            require_memo_activation_height: None,
            asset_orchard_pricing_enforcement_activation_height: None,
            asset_orchard_pricing_max_nav_age_blocks: None,
            external_lane_release_caps: postfiat_types::ExternalLaneReleaseCaps::genesis(),
            external_lane_committees: postfiat_types::ExternalLaneCommittees::genesis(),
            external_lane_governed: ExternalLaneGovernedInputs::NONE,
            external_lane_export_root_activation_height: None,
            fee_schedule_v1_activation_height: None,
            fee_schedule_v2_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            fastpay_fee_v1_activation_height: None,
            nft_scaling_v1_activation_height: None,
            asset_gate_v1_activation_height: None,
            dex_fill_budget_v1_activation_height: None,
            dex_limit_price_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            navcoin_vault_safety_v1_activation_height: None,
            vault_bridge_deposit_liveness_v1_activation_height: None,
            arbitrum_bridge_retirement_v1_activation_height: None,
            pfusdc_arc_recovery_v1_activation_height: None,
            bridge_exit_root_activation_height: None,
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            fastpay_committee_rules_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_redemption_v1_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_governance: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
        }
    }

    pub const fn wan_devnet_legacy_nav_replay() -> Self {
        Self {
            root_accounts_active: false,
            deposit_account_hash: None,
            account_window_blocks: 100,
            allow_legacy_nav_subscription_source_root: true,
            allow_legacy_cash_omitted_sp1_verified_net_assets: true,
            emit_legacy_domainless_withdrawal_packet: false,
            reject_legacy_domainless_withdrawal_packet_state: false,
            allow_unverified_pftl_uniswap_bridge_replay: true,
            allow_incremental_age_release_replay: false,
            allow_legacy_pftl_uniswap_disabled_live_value_replay: false,
            allow_legacy_non_nav_spread_supply_omission: false,
            allow_legacy_base_only_vault_reserve_supply: false,
            bridge_verification_activation_height: Some(0),
            orchard_aware_bridge_claim_activation_height: Some(0),
            solana_exit_heights: None,
            solana_exit_open_height: None,
            solana_exit_min_atoms: postfiat_types::solana_exit::DEFAULT_MIN_WITHDRAWAL_ATOMS,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: None,
            atomic_swap_paused: false,
            yolo_target_activation_height: None,
            recipient_format_activation_height: None,
            rejected_tx_fee_activation_height: None,
            require_memo_activation_height: None,
            asset_orchard_pricing_enforcement_activation_height: None,
            asset_orchard_pricing_max_nav_age_blocks: None,
            external_lane_release_caps: postfiat_types::ExternalLaneReleaseCaps::genesis(),
            external_lane_committees: postfiat_types::ExternalLaneCommittees::genesis(),
            external_lane_governed: ExternalLaneGovernedInputs::NONE,
            external_lane_export_root_activation_height: None,
            fee_schedule_v1_activation_height: None,
            fee_schedule_v2_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            fastpay_fee_v1_activation_height: None,
            nft_scaling_v1_activation_height: None,
            asset_gate_v1_activation_height: None,
            dex_fill_budget_v1_activation_height: None,
            dex_limit_price_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            navcoin_vault_safety_v1_activation_height: None,
            vault_bridge_deposit_liveness_v1_activation_height: None,
            arbitrum_bridge_retirement_v1_activation_height: None,
            pfusdc_arc_recovery_v1_activation_height: None,
            bridge_exit_root_activation_height: None,
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            fastpay_committee_rules_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_redemption_v1_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_governance: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
        }
    }

    pub const fn wan_devnet_legacy_cash_omitted_sp1_replay() -> Self {
        Self {
            root_accounts_active: false,
            deposit_account_hash: None,
            account_window_blocks: 100,
            allow_legacy_nav_subscription_source_root: true,
            allow_legacy_cash_omitted_sp1_verified_net_assets: true,
            emit_legacy_domainless_withdrawal_packet: false,
            reject_legacy_domainless_withdrawal_packet_state: false,
            allow_unverified_pftl_uniswap_bridge_replay: true,
            allow_incremental_age_release_replay: false,
            allow_legacy_pftl_uniswap_disabled_live_value_replay: false,
            allow_legacy_non_nav_spread_supply_omission: false,
            allow_legacy_base_only_vault_reserve_supply: false,
            bridge_verification_activation_height: Some(0),
            orchard_aware_bridge_claim_activation_height: Some(0),
            solana_exit_heights: None,
            solana_exit_open_height: None,
            solana_exit_min_atoms: postfiat_types::solana_exit::DEFAULT_MIN_WITHDRAWAL_ATOMS,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: None,
            atomic_swap_paused: false,
            yolo_target_activation_height: None,
            recipient_format_activation_height: None,
            rejected_tx_fee_activation_height: None,
            require_memo_activation_height: None,
            asset_orchard_pricing_enforcement_activation_height: None,
            asset_orchard_pricing_max_nav_age_blocks: None,
            external_lane_release_caps: postfiat_types::ExternalLaneReleaseCaps::genesis(),
            external_lane_committees: postfiat_types::ExternalLaneCommittees::genesis(),
            external_lane_governed: ExternalLaneGovernedInputs::NONE,
            external_lane_export_root_activation_height: None,
            fee_schedule_v1_activation_height: None,
            fee_schedule_v2_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            fastpay_fee_v1_activation_height: None,
            nft_scaling_v1_activation_height: None,
            asset_gate_v1_activation_height: None,
            dex_fill_budget_v1_activation_height: None,
            dex_limit_price_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            navcoin_vault_safety_v1_activation_height: None,
            vault_bridge_deposit_liveness_v1_activation_height: None,
            arbitrum_bridge_retirement_v1_activation_height: None,
            pfusdc_arc_recovery_v1_activation_height: None,
            bridge_exit_root_activation_height: None,
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            fastpay_committee_rules_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_redemption_v1_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_governance: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
        }
    }

    pub const fn wan_devnet_legacy_strict_domain_validation() -> Self {
        Self {
            root_accounts_active: false,
            deposit_account_hash: None,
            account_window_blocks: 100,
            allow_legacy_nav_subscription_source_root: false,
            allow_legacy_cash_omitted_sp1_verified_net_assets: false,
            emit_legacy_domainless_withdrawal_packet: false,
            reject_legacy_domainless_withdrawal_packet_state: true,
            allow_unverified_pftl_uniswap_bridge_replay: true,
            allow_incremental_age_release_replay: false,
            allow_legacy_pftl_uniswap_disabled_live_value_replay: false,
            allow_legacy_non_nav_spread_supply_omission: false,
            allow_legacy_base_only_vault_reserve_supply: false,
            bridge_verification_activation_height: Some(0),
            orchard_aware_bridge_claim_activation_height: Some(0),
            solana_exit_heights: None,
            solana_exit_open_height: None,
            solana_exit_min_atoms: postfiat_types::solana_exit::DEFAULT_MIN_WITHDRAWAL_ATOMS,
            pfusdc_source_series_activation_height: None,
            atomic_swap_activation_height: None,
            atomic_swap_paused: false,
            yolo_target_activation_height: None,
            recipient_format_activation_height: None,
            rejected_tx_fee_activation_height: None,
            require_memo_activation_height: None,
            asset_orchard_pricing_enforcement_activation_height: None,
            asset_orchard_pricing_max_nav_age_blocks: None,
            external_lane_release_caps: postfiat_types::ExternalLaneReleaseCaps::genesis(),
            external_lane_committees: postfiat_types::ExternalLaneCommittees::genesis(),
            external_lane_governed: ExternalLaneGovernedInputs::NONE,
            external_lane_export_root_activation_height: None,
            fee_schedule_v1_activation_height: None,
            fee_schedule_v2_activation_height: None,
            fastpay_pruning_v1_activation_height: None,
            fastpay_fee_v1_activation_height: None,
            nft_scaling_v1_activation_height: None,
            asset_gate_v1_activation_height: None,
            dex_fill_budget_v1_activation_height: None,
            dex_limit_price_v1_activation_height: None,
            orchard_deposit_binding_v1_activation_height: None,
            navcoin_vault_safety_v1_activation_height: None,
            vault_bridge_deposit_liveness_v1_activation_height: None,
            arbitrum_bridge_retirement_v1_activation_height: None,
            pfusdc_arc_recovery_v1_activation_height: None,
            bridge_exit_root_activation_height: None,
            orchard_ingress_binding_v1_activation_height: None,
            asset_orchard_sound_circuits_v1_activation_height: None,
            fastpay_committee_rules_v1_activation_height: None,
            fastpay_recovery_v2_activation_height: None,
            fastpay_redemption_v1_activation_height: None,
            fastpay_compact_recovery_activation_height: None,
            fastpay_require_input_commitment: false,
            escrow_security_v2_activation_height: None,
            solana_epoch_history_bounds_v1_activation_height: None,
            navcoin_valuation_scale_v1_activation_height: None,
            bridge_governance: None,
            bridge_quorum_policy_v2_activation_height: None,
            bridge_cancel_v2_activation_height: None,
            navcoin_overlay_guardrails_v1_activation_height: None,
        }
    }

    pub const fn with_bridge_verification_activation_height(
        mut self,
        bridge_verification_activation_height: Option<u64>,
    ) -> Self {
        self.bridge_verification_activation_height = bridge_verification_activation_height;
        self
    }

    pub const fn with_orchard_aware_bridge_claim_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.orchard_aware_bridge_claim_activation_height = activation_height;
        self
    }

    pub fn orchard_aware_bridge_claim_active(&self, block_height: u64) -> bool {
        self.orchard_aware_bridge_claim_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub fn with_governed_solana_exit(
        mut self,
        genesis: &Genesis,
        governance: &postfiat_types::GovernanceState,
    ) -> Self {
        self.solana_exit_open_height = postfiat_types::solana_exit::open_height(governance);
        self.solana_exit_min_atoms = postfiat_types::solana_exit::min_withdrawal_atoms(governance);
        self.solana_exit_heights = postfiat_types::solana_exit::registered(governance)
            .filter(|(_, a)| {
                a.chain_id == genesis.chain_id && a.genesis_hash == genesis_hash(genesis)
            })
            .map(|(record, _)| (record.authorized_height, record.profile.expires_at_height));
        self
    }

    pub const fn with_pfusdc_source_series_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.pfusdc_source_series_activation_height = activation_height;
        self
    }

    pub fn pfusdc_source_series_active(&self, block_height: u64) -> bool {
        self.pfusdc_source_series_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_incremental_age_release_replay(mut self) -> Self {
        self.allow_incremental_age_release_replay = true;
        self
    }

    pub const fn with_legacy_pftl_uniswap_disabled_live_value_replay(mut self) -> Self {
        self.allow_legacy_pftl_uniswap_disabled_live_value_replay = true;
        self
    }

    pub const fn with_legacy_non_nav_spread_supply_omission(mut self) -> Self {
        self.allow_legacy_non_nav_spread_supply_omission = true;
        self
    }

    #[cfg(test)]
    pub const fn with_unverified_pftl_uniswap_bridge_fixture(mut self) -> Self {
        self.allow_unverified_pftl_uniswap_bridge_replay = true;
        self
    }

    pub fn bridge_verification_rules_active(&self, block_height: u64) -> bool {
        self.bridge_verification_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_atomic_swap_activation_height(
        mut self,
        atomic_swap_activation_height: Option<u64>,
    ) -> Self {
        self.atomic_swap_activation_height = atomic_swap_activation_height;
        self
    }

    pub const fn with_external_lane_export_root_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.external_lane_export_root_activation_height = activation_height;
        self
    }

    pub fn external_lane_export_root_active(&self, block_height: u64) -> bool {
        self.external_lane_export_root_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub fn atomic_swap_active(&self, block_height: u64) -> bool {
        !self.atomic_swap_paused
            && self
                .atomic_swap_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_atomic_swap_paused(mut self, paused: bool) -> Self {
        self.atomic_swap_paused = paused;
        self
    }

    pub const fn with_recipient_format_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.recipient_format_activation_height = activation_height;
        self
    }

    pub fn recipient_format_active(&self, block_height: u64) -> bool {
        self.recipient_format_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_rejected_tx_fee_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.rejected_tx_fee_activation_height = activation_height;
        self
    }

    pub fn rejected_tx_fee_active(&self, block_height: u64) -> bool {
        self.rejected_tx_fee_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_require_memo_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.require_memo_activation_height = activation_height;
        self
    }

    pub fn require_memo_active(&self, block_height: u64) -> bool {
        self.require_memo_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_asset_orchard_pricing_enforcement(
        mut self,
        activation_height: Option<u64>,
        max_nav_age_blocks: Option<u64>,
    ) -> Self {
        self.asset_orchard_pricing_enforcement_activation_height = activation_height;
        self.asset_orchard_pricing_max_nav_age_blocks = max_nav_age_blocks;
        self
    }

    pub fn asset_orchard_pricing_enforced(&self, block_height: u64) -> bool {
        self.asset_orchard_pricing_enforcement_activation_height
            .is_some_and(|activation_height| block_height >= activation_height)
    }

    pub const fn with_fee_schedule_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fee_schedule_v1_activation_height = activation_height;
        self
    }

    pub const fn with_fee_schedule_v2_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fee_schedule_v2_activation_height = activation_height;
        self
    }

    pub fn fee_schedule_v2_active(&self, height: u64) -> bool {
        self.fee_schedule_v1_active(height)
            && self.fee_schedule_v2_activation_height.is_some_and(|h| h > 0 && height >= h)
    }

    fn with_fee_schedule_v1_genesis(mut self, genesis: &Genesis) -> Self {
        self.fee_schedule_v1_activation_height = self.fee_schedule_v1_activation_height
            .into_iter().chain(genesis.fee_schedule_v1_activation_height)
            .filter(|&h| h > 0).min();
        self
    }

    pub fn fee_schedule_v1_active(&self, block_height: u64) -> bool {
        self.fee_schedule_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    fn fee_schedule_v1_for_genesis(&self, genesis: &Genesis, height: u64) -> bool {
        self.fee_schedule_v1_active(height)
            || genesis.fee_schedule_v1_activation_height.is_some_and(|h| h > 0 && height >= h)
    }

    pub const fn with_fastpay_pruning_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fastpay_pruning_v1_activation_height = activation_height;
        self
    }

    pub fn fastpay_pruning_v1_active(&self, block_height: u64) -> bool {
        self.fastpay_pruning_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_fastpay_fee_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fastpay_fee_v1_activation_height = activation_height;
        self
    }

    pub fn fastpay_fee_v1_active(&self, block_height: u64) -> bool {
        self.fastpay_fee_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_nft_scaling_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.nft_scaling_v1_activation_height = activation_height;
        self
    }

    pub fn nft_scaling_v1_active(&self, block_height: u64) -> bool {
        self.nft_scaling_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_asset_gate_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.asset_gate_v1_activation_height = activation_height;
        self
    }

    pub fn asset_gate_v1_active(&self, block_height: u64) -> bool {
        self.asset_gate_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_vault_bridge_deposit_liveness_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.vault_bridge_deposit_liveness_v1_activation_height = activation_height;
        self
    }

    pub const fn with_arbitrum_bridge_retirement_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.arbitrum_bridge_retirement_v1_activation_height = activation_height;
        self
    }

    pub fn arbitrum_bridge_retirement_v1_active(&self, block_height: u64) -> bool {
        self.arbitrum_bridge_retirement_v1_activation_height
            .is_some_and(|height| height > 0 && block_height >= height)
    }

    pub const fn with_pfusdc_arc_recovery_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
        bridge_exit_root_height: Option<u64>,
    ) -> Self {
        self.pfusdc_arc_recovery_v1_activation_height = activation_height;
        self.bridge_exit_root_activation_height = bridge_exit_root_height;
        self
    }

    /// From this height a pfUSDC Arc deposit proof for the pinned Arc block or
    /// an older one is admitted under the pinned validator set, and an
    /// expired, unclaimed deposit record can be proposed again. Before it, or
    /// when unset, the historical rules apply so archived blocks replay
    /// unchanged.
    pub fn vault_bridge_deposit_liveness_v1_active(&self, block_height: u64) -> bool {
        self.vault_bridge_deposit_liveness_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }
    pub fn pfusdc_arc_recovery_v1_active(&self, block_height: u64) -> bool {
        self.pfusdc_arc_recovery_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_dex_fill_budget_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.dex_fill_budget_v1_activation_height = activation_height;
        self
    }

    pub const fn with_dex_limit_price_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.dex_limit_price_v1_activation_height = activation_height;
        self
    }

    pub fn dex_fill_budget_v1_activation_height(&self, genesis: &Genesis) -> Option<u64> {
        [
            genesis.dex_fill_budget_v1_activation_height,
            self.dex_fill_budget_v1_activation_height,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    pub const fn with_orchard_deposit_binding_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.orchard_deposit_binding_v1_activation_height = activation_height;
        self
    }

    /// Effective `orchard_deposit_binding_v1` height: the earliest of the
    /// genesis field and the governed height. `None` means never scheduled.
    pub fn orchard_deposit_binding_v1_activation_height(&self, genesis: &Genesis) -> Option<u64> {
        [
            genesis.orchard_deposit_binding_v1_activation_height,
            self.orchard_deposit_binding_v1_activation_height,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Whether `orchard_deposit_binding_v1` is enforced at `block_height`.
    pub fn orchard_deposit_binding_v1_active(&self, genesis: &Genesis, block_height: u64) -> bool {
        self.orchard_deposit_binding_v1_activation_height(genesis)
            .is_some_and(|activation| activation > 0 && block_height >= activation)
    }

    pub const fn with_navcoin_vault_safety_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.navcoin_vault_safety_v1_activation_height = activation_height;
        self
    }

    /// From this height primary redemption and NAV redeem settlement round
    /// the base value down (toward the vault), backing capacity and the
    /// alignment reserve minimum round up, and B23 facility minting refuses
    /// a paused or value-disabled route. Before it, or when unset, the
    /// historical rules apply so archived blocks replay unchanged.
    pub fn navcoin_vault_safety_v1_active(&self, block_height: u64) -> bool {
        self.navcoin_vault_safety_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_orchard_ingress_binding_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.orchard_ingress_binding_v1_activation_height = activation_height;
        self
    }

    /// From this height `asset_orchard_ingress_v2` must carry a valid
    /// commitment opening matching the burned asset and amount under the
    /// chain's pool domain, and `asset_orchard_egress_v1` enforces the
    /// governed egress policy registry. Before it, or when unset, historical
    /// behavior applies so archived chains replay byte-identically.
    pub fn orchard_ingress_binding_v1_active(&self, block_height: u64) -> bool {
        self.orchard_ingress_binding_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_asset_orchard_sound_circuits_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.asset_orchard_sound_circuits_v1_activation_height = activation_height;
        self
    }

    /// From this height live AssetOrchard verification requires the sound
    /// `v5` swap and `v3` one-note private-egress/private-primary circuits and
    /// refuses prior circuit IDs with named replay-only codes. Unset or below
    /// this height keeps the prior live `v4`/`v2` behaviour for replay.
    pub fn asset_orchard_sound_circuits_v1_active(&self, block_height: u64) -> bool {
        self.asset_orchard_sound_circuits_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_fastpay_committee_rules_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fastpay_committee_rules_v1_activation_height = activation_height;
        self
    }

    pub fn fastpay_committee_rules_v1_active(&self, block_height: u64) -> bool {
        self.fastpay_committee_rules_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_fastpay_recovery_v2_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fastpay_recovery_v2_activation_height = activation_height;
        self
    }

    pub fn fastpay_recovery_v2_active(&self, block_height: u64) -> bool {
        self.fastpay_recovery_v2_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_fastpay_redemption_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.fastpay_redemption_v1_activation_height = activation_height;
        self
    }

    pub fn fastpay_redemption_v1_active(&self, block_height: u64) -> bool {
        self.fastpay_redemption_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_escrow_security_v2_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.escrow_security_v2_activation_height = activation_height;
        self
    }

    pub const fn with_solana_epoch_history_bounds_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.solana_epoch_history_bounds_v1_activation_height = activation_height;
        self
    }

    pub fn solana_epoch_history_bounds_v1_active(
        &self,
        genesis: &Genesis,
        block_height: u64,
    ) -> bool {
        genesis
            .solana_epoch_history_bounds_v1_activation_height
            .or(self.solana_epoch_history_bounds_v1_activation_height)
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_navcoin_valuation_scale_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.navcoin_valuation_scale_v1_activation_height = activation_height;
        self
    }

    pub fn navcoin_valuation_scale_v1_active(&self, block_height: u64) -> bool {
        self.navcoin_valuation_scale_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub fn navcoin_valuation_scale_v1_active_for_genesis(
        &self,
        genesis: &Genesis,
        block_height: u64,
    ) -> bool {
        genesis
            .navcoin_valuation_scale_v1_activation_height
            .or(self.navcoin_valuation_scale_v1_activation_height)
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_bridge_quorum_policy_v2_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.bridge_quorum_policy_v2_activation_height = activation_height;
        self
    }

    pub fn bridge_quorum_policy_v2_active(&self, block_height: u64) -> bool {
        self.bridge_quorum_policy_v2_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub fn bridge_quorum_policy_v2_active_for_genesis(
        &self,
        genesis: &Genesis,
        block_height: u64,
    ) -> bool {
        genesis
            .bridge_quorum_policy_v2_activation_height
            .or(self.bridge_quorum_policy_v2_activation_height)
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_bridge_cancel_v2_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.bridge_cancel_v2_activation_height = activation_height;
        self
    }

    pub fn bridge_cancel_v2_active(&self, block_height: u64) -> bool {
        self.bridge_cancel_v2_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub fn bridge_cancel_v2_active_for_genesis(
        &self,
        genesis: &Genesis,
        block_height: u64,
    ) -> bool {
        genesis
            .bridge_cancel_v2_activation_height
            .or(self.bridge_cancel_v2_activation_height)
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub const fn with_navcoin_overlay_guardrails_v1_activation_height(
        mut self,
        activation_height: Option<u64>,
    ) -> Self {
        self.navcoin_overlay_guardrails_v1_activation_height = activation_height;
        self
    }

    /// Private primary execution also has standalone callers. Resolve the
    /// same genesis overrides as the public asset dispatcher before use.
    pub fn with_nav_genesis(mut self, genesis: &Genesis) -> Self {
        self.navcoin_overlay_guardrails_v1_activation_height = genesis.navcoin_overlay_guardrails_v1_activation_height.or(self.navcoin_overlay_guardrails_v1_activation_height);
        self.bridge_quorum_policy_v2_activation_height = genesis.bridge_quorum_policy_v2_activation_height.or(self.bridge_quorum_policy_v2_activation_height);
        self.bridge_cancel_v2_activation_height = genesis.bridge_cancel_v2_activation_height.or(self.bridge_cancel_v2_activation_height);
        self.navcoin_valuation_scale_v1_activation_height = genesis.navcoin_valuation_scale_v1_activation_height.or(self.navcoin_valuation_scale_v1_activation_height);
        self
    }

    pub fn navcoin_overlay_guardrails_v1_active(&self, block_height: u64) -> bool {
        self.navcoin_overlay_guardrails_v1_activation_height
            .is_some_and(|a| a > 0 && block_height >= a)
    }

    pub fn navcoin_overlay_guardrails_v1_active_for_genesis(
        &self,
        genesis: &Genesis,
        block_height: u64,
    ) -> bool {
        genesis
            .navcoin_overlay_guardrails_v1_activation_height
            .or(self.navcoin_overlay_guardrails_v1_activation_height)
            .is_some_and(|a| a > 0 && block_height >= a)
    }
}

/// Deterministic one-time activation migration of `ledger.nfts` into keyed maps
/// (`nfts_by_id`, `used_nft_serials`, `nft_collection_policies`) once
/// `nft_scaling_v1_activation_height` is reached.
pub fn migrate_nfts_to_keyed_state_if_needed(
    ledger: &mut LedgerState,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
) {
    let compatibility = compatibility.without_bridge_bindings();
    if !compatibility.nft_scaling_v1_active(block_height) || ledger.nfts.is_empty() {
        return;
    }
    audit_ledger_fixture!(
        ledger,
        "block.nft_activation",
        migrate_nfts_to_keyed_state_if_needed(ledger, block_height, compatibility)
    );
    let legacy_nfts = std::mem::take(&mut ledger.nfts);
    for nft in legacy_nfts {
        let policy_key =
            postfiat_types::nft_collection_policy_key(&nft.issuer, &nft.collection_id);
        ledger
            .nft_collection_policies
            .entry(policy_key)
            .or_insert_with(|| postfiat_types::NftCollectionPolicyV1 {
                issuer: nft.issuer.clone(),
                collection_id: nft.collection_id.clone(),
                collection_flags: nft.collection_flags,
                first_minted_height: 0,
            });
        ledger
            .used_nft_serials
            .entry(nft.nft_id.clone())
            .or_insert(0);
        if !nft.burned { ledger.nfts_by_id.insert(nft.nft_id.clone(), nft); }
    }
}

fn check_reserve_nav_floor(
    operation: &NavReserveSubmitOperation,
    nav_unit_scale: u128,
) -> Result<(), (&'static str, String)> {
    if operation.circulating_supply != 0 {
        let exact_nav = nav_per_unit_floor_with_unit_scale(
            operation.verified_net_assets,
            operation.circulating_supply,
            nav_unit_scale,
        )
        .map_err(|error| ("nav_reserve_nav_floor_mismatch", error))?;
        if operation.nav_per_unit != exact_nav {
            return Err((
                "nav_reserve_nav_floor_mismatch",
                "provider-neutral reserve packet NAV must equal the exact conservative floor of verified assets over circulating supply"
                    .to_string(),
            ));
        }
    }
    Ok(())
}

fn domain_chain(domain: &str) -> Option<u64> {
    let (prefix, rest) = domain.split_once(':')?;
    if prefix != VAULT_BRIDGE_DEPOSIT_SOURCE_DOMAIN_PREFIX {
        return None;
    }
    rest.split(':').next()?.parse().ok()
}

fn destination_chain(dest: &str) -> Option<u64> {
    dest.strip_prefix("evm-erc20:")?
        .split(':')
        .next()?
        .parse()
        .ok()
}

fn arbitrum_domain(domain: &str) -> bool {
    domain_chain(domain).is_some_and(|id| postfiat_types::is_arbitrum_bridge("", id))
}

fn retired_bucket(ledger: &LedgerState, bucket_id: &str) -> bool {
    ledger
        .vault_bridge_bucket(bucket_id)
        .is_some_and(|b| arbitrum_domain(&b.source_domain))
}

fn arbitrum_destination(dest: &str) -> bool {
    destination_chain(dest).is_some_and(|id| postfiat_types::is_arbitrum_bridge("", id))
}

/// Check the ledger at ratification, including historical routes whose asset has rotated.
pub fn arbitrum_bridge_outstanding_exposure_reason(
    ledger: &LedgerState,
    block_height: u64,
) -> Option<&'static str> {
    use postfiat_types::{
        is_arbitrum_bridge, FAST_INGRESS_MINT_STATUS_ESCROWED, FAST_INGRESS_MINT_STATUS_FINAL,
        FAST_INGRESS_MINT_STATUS_RELEASED_UNCONFIRMED,
    };
    use std::collections::BTreeSet;

    const BONDED: &str =
        "Arbitrum bridge retirement requires zero open Arbitrum bonded fast-ingress exposure";
    let mut unclaimed_finals = BTreeSet::new();
    for campaign in &ledger.fast_ingress_campaigns {
        if campaign.exposure_total_atoms > 0
            && ledger
                .ethereum_arbitrum_finality_state(
                    &campaign.route_profile_hash,
                    campaign.route_epoch,
                )
                .is_some_and(|state| is_arbitrum_bridge("", state.arbitrum_chain_id))
        {
            return Some(BONDED);
        }
        for mint in &campaign.mints {
            if !is_arbitrum_bridge("", mint.source_chain_id) {
                continue;
            }
            if campaign.exposure_total_atoms > 0
                || matches!(
                    mint.status.as_str(),
                    FAST_INGRESS_MINT_STATUS_ESCROWED
                        | FAST_INGRESS_MINT_STATUS_RELEASED_UNCONFIRMED
                )
            {
                return Some(BONDED);
            }
            if mint.status == FAST_INGRESS_MINT_STATUS_FINAL && !mint.claimed {
                unclaimed_finals.insert((
                    &campaign.asset_id,
                    &campaign.route_profile_hash,
                    &mint.deposit_id,
                ));
            }
        }
    }

    // Match the lifecycle's asset, route and deposit keys. A missing record
    // cannot establish that a final mint expired or was already claimed.
    let claims: BTreeSet<_> = ledger
        .vault_bridge_allocations
        .iter()
        .filter_map(|a| {
            a.consumer_id
                .strip_prefix("vault_bridge_deposit_claim:")
                .map(|root| (&a.asset_id, root))
        })
        .collect();
    let mut live_deposit = false;
    for d in &ledger.vault_bridge_deposits {
        if block_height > d.expires_at_height
            || claims.contains(&(&d.asset_id, d.evidence_root.as_str()))
        {
            unclaimed_finals.remove(&(&d.asset_id, &d.policy_hash, &d.evidence.deposit_id));
        } else if matches!(
            d.status.as_str(),
            VAULT_BRIDGE_DEPOSIT_STATUS_PENDING | VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED
        ) && (is_arbitrum_bridge(&d.source_proof_kind, d.evidence.source_chain_id)
            || arbitrum_domain(&d.evidence.source_domain()))
        {
            live_deposit = true;
        }
    }
    if !unclaimed_finals.is_empty() {
        return Some(BONDED);
    }
    if ledger.vault_bridge_redemptions.iter().any(|r| {
        r.state == VAULT_BRIDGE_REDEMPTION_STATE_PENDING
            && (is_arbitrum_bridge("", r.withdrawal_packet.source_chain_id)
                || arbitrum_destination(&r.destination_ref)
                || retired_bucket(ledger, &r.bucket_id))
    }) {
        return Some("Arbitrum bridge retirement requires zero pending Arbitrum redemptions");
    }
    if ledger.vault_bridge_bucket_states.iter().any(|b| {
        (b.outstanding_vault_bridge_atoms > 0 || b.redemption_queue_atoms > 0)
            && arbitrum_domain(&b.source_domain)
    }) {
        return Some("Arbitrum bridge retirement requires zero outstanding Arbitrum bucket supply and redemption queue");
    }
    if live_deposit {
        return Some("Arbitrum bridge retirement requires zero live Arbitrum deposits");
    }
    if ledger.vault_bridge_receipts.iter().any(|r| {
        (matches!(
            r.status.as_str(),
            VAULT_BRIDGE_RECEIPT_STATUS_PENDING | VAULT_BRIDGE_RECEIPT_STATUS_FINALIZED
        ) || (r.status == VAULT_BRIDGE_RECEIPT_STATUS_COUNTED
            && r.counted_value_atoms > r.allocated_value_atoms))
            && block_height <= r.expires_at_height
            && arbitrum_domain(&r.source_domain)
    }) {
        return Some("Arbitrum bridge retirement requires zero live Arbitrum receipts");
    }
    None
}

/// Apply only after the governed cutover. Route admission and execution must
/// agree on new operations. Existing deposits and withdrawals stay pinned.
pub fn arbitrum_bridge_retirement_rejection(
    ledger: &LedgerState,
    operation: &AssetTransactionOperation,
) -> Option<(&'static str, &'static str)> {
    use postfiat_types::is_arbitrum_bridge;
    use AssetTransactionOperation as Op;

    let retired_profile = |kind: &str, class: &str| {
        let chain = class
            .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
            .and_then(domain_chain);
        is_arbitrum_bridge(kind, chain.unwrap_or_default())
    };
    let retired_binding = |id: &str| {
        ledger
            .nav_proof_profile(id)
            .is_some_and(|p| retired_profile(&p.verifier_kind, &p.source_class))
    };
    let retired_asset = |id: &str| {
        ledger
            .nav_asset(id)
            .is_some_and(|asset| retired_binding(&asset.proof_profile))
    };

    match operation {
        Op::NavProfileRegister(op) if retired_profile(&op.verifier_kind, &op.source_class) => {
            Some((
                "arbitrum_bridge_profile_retired",
                "Arbitrum bridge profile registration is retired",
            ))
        }
        Op::NavAssetRegister(op) if retired_binding(&op.proof_profile) => Some((
            "arbitrum_bridge_asset_retired",
            "Arbitrum bridge asset binding is retired",
        )),
        Op::VaultBridgeDepositPropose(op)
            if is_arbitrum_bridge(&op.source_proof_kind, op.evidence.source_chain_id)
                || retired_asset(&op.asset_id) =>
        {
            Some((
                "arbitrum_bridge_deposit_retired",
                "Arbitrum bridge deposit proposals are retired",
            ))
        }
        Op::VaultBridgeReceiptSubmit(op)
            if arbitrum_domain(&op.source_domain)
                || op
                    .bridge_deposit_evidence
                    .as_ref()
                    .is_some_and(|e| is_arbitrum_bridge("", e.source_chain_id))
                || retired_asset(&op.asset_id) =>
        {
            Some((
                "arbitrum_bridge_receipt_retired",
                "Arbitrum bridge receipt submission is retired",
            ))
        }
        // Minting and burns use the pinned bucket even when the asset's active profile differs.
        Op::VaultBridgeMintFromReceipts(op) if retired_bucket(ledger, &op.bucket_id) => Some((
            "arbitrum_bridge_mint_retired",
            "Arbitrum bridge minting from receipts is retired",
        )),
        Op::VaultBridgeBurnToRedeem(op)
            if retired_bucket(ledger, &op.bucket_id)
                || arbitrum_destination(&op.destination_ref) =>
        {
            Some((
                "arbitrum_bridge_burn_retired",
                "Arbitrum bridge burn-to-redeem is retired",
            ))
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_asset_operation<'a>(
    genesis: &Genesis,
    prior: &'a LedgerState,
    ledger: &mut LedgerState,
    transaction: &'a SignedAssetTransaction,
    block_height: u64,
    compatibility: AssetExecutionRules<'_>,
    orchard_balances: &[AssetOrchardAssetBalance],
    bridge_hold_events: &mut Vec<postfiat_types::AssetBridgeHoldReceiptEventV1>,
    reserve_proof: &mut Option<ReserveProof<'a>>,
) -> Result<(), (&'static str, String)> {
    let bridge_rules = compatibility;
    let compatibility = compatibility.without_bridge_bindings();
    use AssetTransactionOperation as Op;
    let op = &transaction.unsigned.operation;
    if compatibility.arbitrum_bridge_retirement_v1_active(block_height) {
        if let Some((code, message)) = arbitrum_bridge_retirement_rejection(prior, op) {
            return Err((code, message.into()));
        }
    }
    let nav_gate = genesis
        .navcoin_overlay_guardrails_v1_activation_height
        .or(compatibility.navcoin_overlay_guardrails_v1_activation_height)
        .filter(|&gate| gate != 0 && block_height >= gate);
    let bridge = matches!(op, Op::PftlUniswapRouteInit(_) | Op::PftlUniswapRouteInitV2(_)
        | Op::PftlUniswapExportDebit(_) | Op::PftlUniswapRefundSource(_)
        | Op::PftlUniswapDestinationConsume(_) | Op::PftlUniswapReturnImport(_));
    let hardened = compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height);
    if (bridge && hardened
        && !compatibility.bridge_quorum_policy_v2_active_for_genesis(genesis, block_height))
        || (nav_gate.is_some() && nav_overlay::requires_overlay(prior, op)
            && !(compatibility.bridge_quorum_policy_v2_active_for_genesis(genesis, block_height)
                && compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height)
                && compatibility.navcoin_valuation_scale_v1_active_for_genesis(genesis, block_height)
                && compatibility.navcoin_vault_safety_v1_active(block_height)))
    {
        return Err((postfiat_types::BRIDGE_GUARDRAIL_PREREQUISITE_MISSING,
            "dependent bridge or NAV guardrails are not active".into()));
    }
    pilot_preflight(prior, op, block_height)?;
    let price = match nav_gate {
        Some(gate) => nav_overlay::prepare(prior, op, block_height, gate, orchard_balances)?,
        None => None,
    };
    match &transaction.unsigned.operation {
        AssetTransactionOperation::SolanaBridgeProof(operation) => {
            if transaction.unsigned.transaction_kind != "solana_bridge_proof_v1" {
                return Err(("wrong_transaction_kind", "Solana proof transaction kind differs".into()));
            }
            solana_bridge::apply_proof(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
                orchard_balances,
                bridge_hold_events,
            )
        }
        AssetTransactionOperation::YoloTargetRegisterV1(operation) => {
            if transaction.unsigned.transaction_kind != postfiat_types::YOLO_TARGET_REGISTER_TRANSACTION_KIND_V1 {
                return Err(("wrong_transaction_kind", "target registration transaction kind differs".to_string()));
            }
            require_yolo_target_activation(compatibility, block_height)?;
            register_yolo_target_run(ledger, operation, block_height)
        }
        AssetTransactionOperation::YoloTargetSubmitV1(operation) => {
            if transaction.unsigned.transaction_kind != postfiat_types::YOLO_TARGET_SUBMIT_TRANSACTION_KIND_V1 {
                return Err(("wrong_transaction_kind", "target submission transaction kind differs".to_string()));
            }
            require_yolo_target_activation(compatibility, block_height)?;
            submit_yolo_target_with_schedule(ledger, operation, &asset_transaction_tx_id(transaction),
                block_height, compatibility.fee_schedule_v1_active(block_height))
        }
        AssetTransactionOperation::AssetCreate(operation) => {
            if transaction.unsigned.transaction_kind != ASSET_CREATE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "asset_create transaction kind mismatch".to_string(),
                ));
            }
            let mut asset = AssetDefinition::new(
                &genesis.chain_id,
                operation.issuer.clone(),
                operation.code.clone(),
                operation.version,
                operation.precision,
            )
            .map_err(|error| ("bad_asset_definition", error))?;
            asset.display_name = operation.display_name.clone();
            asset.max_supply = operation.max_supply;
            asset.requires_authorization = operation.requires_authorization;
            asset.freeze_enabled = operation.freeze_enabled;
            asset.clawback_enabled = operation.clawback_enabled;
            asset
                .validate_for_chain(&genesis.chain_id)
                .map_err(|error| ("bad_asset_definition", error))?;
            if ledger.asset_definition(&asset.asset_id).is_some() {
                return Err((
                    "duplicate_asset",
                    format!("asset `{}` already exists", asset.asset_id),
                ));
            }
            ledger.asset_definitions.push(asset);
            Ok(())
        }
        AssetTransactionOperation::TrustSet(operation) => {
            if transaction.unsigned.transaction_kind != TRUST_SET_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "trust_set transaction kind mismatch".to_string(),
                ));
            }
            let (asset_issuer, requires_authorization, freeze_enabled) = {
                let asset = ledger
                    .asset_definition(&operation.asset_id)
                    .ok_or_else(|| {
                        (
                            "missing_asset",
                            format!("asset `{}` does not exist", operation.asset_id),
                        )
                    })?;
                (
                    asset.issuer.clone(),
                    asset.requires_authorization,
                    asset.freeze_enabled,
                )
            };
            if asset_issuer != operation.issuer {
                return Err((
                    "asset_issuer_mismatch",
                    "trust_set issuer does not match asset issuer".to_string(),
                ));
            }
            if ledger.account(&operation.account).is_none() {
                return Err((
                    "missing_trustline_account",
                    format!("trustline account `{}` does not exist", operation.account),
                ));
            }
            let source = transaction.unsigned.source.as_str();
            let line_index = trustline_index(ledger, &operation.account, &operation.asset_id);
            if source == operation.account {
                if operation.authorized || operation.frozen {
                    return Err((
                        "issuer_control_required",
                        "account-signed trust_set cannot set authorization or freeze flags"
                            .to_string(),
                    ));
                }
                if let Some(index) = line_index {
                    let line = &ledger.trustlines[index];
                    if operation.reserve_paid != line.reserve_paid {
                        return Err((
                            "reserve_mismatch",
                            "trust_set reserve_paid must match existing trustline reserve"
                                .to_string(),
                        ));
                    }
                    let reserved_escrows = issued_asset_reserved_total_for_account(
                        ledger,
                        &operation.account,
                        &operation.asset_id,
                        None,
                        None,
                    )?;
                    let required_limit =
                        line.balance.checked_add(reserved_escrows).ok_or_else(|| {
                            (
                                "issued_balance_overflow",
                                "trustline balance and escrow reservations would overflow"
                                    .to_string(),
                            )
                        })?;
                    if required_limit > operation.limit {
                        return Err((
                            "trustline_limit_too_low",
                            "trustline limit cannot be below current balance plus open escrow reservations".to_string(),
                        ));
                    }
                    let line = &mut ledger.trustlines[index];
                    line.limit = operation.limit;
                } else {
                    if operation.reserve_paid < TRUSTLINE_STATE_EXPANSION_FEE {
                        return Err((
                            "reserve_too_low",
                            format!(
                                "trustline reserve_paid must be at least {TRUSTLINE_STATE_EXPANSION_FEE}"
                            ),
                        ));
                    }
                    let mut line = TrustLine::new(
                        operation.account.clone(),
                        operation.issuer.clone(),
                        operation.asset_id.clone(),
                        operation.limit,
                        operation.reserve_paid,
                    )
                    .map_err(|error| ("bad_trustline", error))?;
                    line.authorized = !requires_authorization;
                    ledger.trustlines.push(line);
                }
                Ok(())
            } else if source == operation.issuer {
                let Some(index) = line_index else {
                    return Err((
                        "missing_trustline",
                        "issuer-signed trust_set requires an existing trustline".to_string(),
                    ));
                };
                if !freeze_enabled && operation.frozen {
                    return Err((
                        "freeze_not_enabled",
                        "asset policy does not allow freezing trustlines".to_string(),
                    ));
                }
                let line = &mut ledger.trustlines[index];
                if operation.limit != line.limit || operation.reserve_paid != line.reserve_paid {
                    return Err((
                        "issuer_cannot_change_holder_terms",
                        "issuer-signed trust_set cannot change holder limit or reserve".to_string(),
                    ));
                }
                line.authorized = operation.authorized;
                line.frozen = operation.frozen;
                Ok(())
            } else {
                Err((
                    "unauthorized_source",
                    "trust_set source must be the trustline account or issuer".to_string(),
                ))
            }
        }
        AssetTransactionOperation::IssuedPayment(operation) => {
            if transaction.unsigned.transaction_kind != ISSUED_PAYMENT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "issued_payment transaction kind mismatch".to_string(),
                ));
            }
            // `issued_payment` cannot carry a memo, so it never reaches an
            // account that requires one once the gate is active.
            require_destination_memo(ledger, &operation.to, 0, compatibility, block_height)?;
            apply_issued_payment(genesis, ledger, operation, block_height, compatibility)
        }
        AssetTransactionOperation::IssuedPaymentV2(operation) => {
            if transaction.unsigned.transaction_kind
                != postfiat_types::ISSUED_PAYMENT_V2_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "issued_payment_v2 transaction kind mismatch".to_string(),
                ));
            }
            if !compatibility.require_memo_active(block_height) {
                return Err((
                    "issued_payment_v2_not_active",
                    format!("issued_payment_v2 is not active at block height {block_height}"),
                ));
            }
            require_destination_memo(
                ledger,
                &operation.to,
                operation.memos.len(),
                compatibility,
                block_height,
            )?;
            apply_issued_payment(
                genesis,
                ledger,
                &operation.payment(),
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::FundProtection(op) => {
            let source = ledger.account_mut(&op.funder).ok_or(("missing_sender", "missing funding account".into()))?;
            source.balance = source.balance.checked_sub(op.amount).filter(|balance| *balance >= ACCOUNT_RESERVE)
                .ok_or(("insufficient_funds", "funding must preserve the account reserve".into()))?;
            let authority = ledger.account_mut(&op.recipient).and_then(|a| a.root_authority.as_mut()).filter(|a| a.epoch > 0)
                .ok_or(("unbound_recipient", "funding requires a bound root account".into()))?;
            authority.protection_fees = authority.protection_fees.checked_add(op.amount).ok_or(("amount_overflow", "fee reserve overflow".into()))?;
            Ok(())
        }
        AssetTransactionOperation::RecoverOwnedObject(op) => {
            #[cfg(feature = "new-devnet-accounts")]
            if genesis.root_account_hash.is_some() {
                let idx = root_accounts::recoverable_object(ledger,op,block_height).ok_or(("ineligible_owned_recovery","object version, owner, retirement or reservation does not permit recovery".into()))?;
                if let Some(descriptor) = &op.rebind_descriptor {
                    let id = transaction.account_intent().and_then(|intent| intent.object_id(b"postfiat.fastpay.rebound-object.v1").ok())
                        .ok_or(("invalid_object_intent", "missing object recovery intent".into()))?;
                    let id = id[..64].to_owned();
                    if ledger.owned_objects.iter().any(|object| object.id == id) {
                        return Err(("duplicate_output", "object recovery output already exists".into()));
                    }
                    let object = &mut ledger.owned_objects[idx];
                    object.id = id;
                    object.version = 1;
                    object.owner_pubkey_hex.clone_from(descriptor);
                    return Ok(());
                }
                ledger.owned_objects.remove(idx);
                if op.asset == OWNED_NATIVE_ASSET {
                    let holder = ledger.account_mut(&op.account).ok_or(("missing_sender","missing object owner".into()))?;
                    holder.balance = holder.balance.checked_add(op.amount).ok_or(("amount_overflow","object recovery amount overflow".into()))?;
                } else {
                    credit_owned_issued(ledger, &op.account, &op.asset, op.amount, block_height)
                        .map_err(|_| ("ineligible_owned_recovery", "issued balance cannot receive this object".into()))?;
                }
                return Ok(());
            }
            let _ = op;
            Err(("root_profile_inactive","object recovery requires a root account".into()))
        }
        AssetTransactionOperation::RootPayment(op) => {
            #[cfg(feature = "new-devnet-accounts")]
            if genesis.root_account_hash.is_some() {
                require_destination_memo(ledger, &op.recipient, op.memos.len(), compatibility, block_height)?;
                return root_accounts::apply_payment(ledger, transaction, op, block_height);
            }
            let _ = op;
            Err(("root_profile_inactive", "root account profile is inactive".into()))
        }
        AssetTransactionOperation::SetFastPayGuard(op) => {
            #[cfg(feature = "new-devnet-accounts")]
            if genesis.root_account_hash.is_some() {
                return root_accounts::apply_fastpay_guard(
                    ledger,
                    op,
                    block_height,
                    transaction.unsigned.fee,
                );
            }
            let _ = op;
            Err((
                "root_profile_inactive",
                "FastPay guard requires root accounts".into(),
            ))
        }
        AssetTransactionOperation::AppointEverydayKey(op)
        | AssetTransactionOperation::ReplaceEverydayKey(op) => {
            #[cfg(feature = "new-devnet-accounts")]
            if genesis.root_account_hash.is_some() {
                return root_accounts::apply_control(ledger, transaction, op, block_height);
            }
            let _ = op;
            Err(("root_profile_inactive", "root account profile is inactive".into()))
        }
        AssetTransactionOperation::AccountSet(operation) => {
            if transaction.unsigned.transaction_kind != postfiat_types::ACCOUNT_SET_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "account_set transaction kind mismatch".to_string(),
                ));
            }
            if !compatibility.require_memo_active(block_height) {
                return Err((
                    "account_set_not_active",
                    format!("account_set is not active at block height {block_height}"),
                ));
            }
            let account = ledger.account_mut(&operation.account).ok_or_else(|| {
                (
                    "missing_account",
                    format!("account_set account `{}` does not exist", operation.account),
                )
            })?;
            account.flags = operation.apply_to(account.flags);
            Ok(())
        }
        AssetTransactionOperation::AssetBurn(operation) => {
            if transaction.unsigned.transaction_kind != ASSET_BURN_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "asset_burn transaction kind mismatch".to_string(),
                ));
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            if asset.issuer != operation.issuer {
                return Err((
                    "asset_issuer_mismatch",
                    "asset_burn issuer does not match asset issuer".to_string(),
                ));
            }
            let gate_active = compatibility.asset_gate_v1_active(block_height);
            if gate_active {
                match asset_gate(
                    ledger,
                    &asset,
                    Some(&operation.owner),
                    None,
                    AssetMovementOpKind::AssetBurn,
                    block_height,
                ) {
                    AssetGateOutcome::Allow | AssetGateOutcome::AllowReturnOnly => {}
                    AssetGateOutcome::RouteToHold { reason_code } => {
                        return Err((reason_code, "asset_burn rejected by asset_gate".to_string()));
                    }
                    AssetGateOutcome::Reject { code, message } => return Err((code, message)),
                }
            }
            let index = trustline_index(ledger, &operation.owner, &operation.asset_id).ok_or_else(
                || {
                    (
                        "missing_trustline",
                        "asset_burn owner has no trustline for asset".to_string(),
                    )
                },
            )?;
            if !gate_active {
                ensure_line_can_move(&asset, &ledger.trustlines[index])?;
            }
            if ledger.trustlines[index].balance < operation.amount {
                return Err((
                    "insufficient_issued_balance",
                    "asset_burn amount exceeds trustline balance".to_string(),
                ));
            }
            ledger.trustlines[index].balance -= operation.amount;
            if gate_active {
                auto_prune_empty_implicit_trustline(ledger, &operation.owner, &operation.asset_id)?;
            }
            Ok(())
        }
        AssetTransactionOperation::AssetClawback(operation) => {
            if transaction.unsigned.transaction_kind != ASSET_CLAWBACK_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "asset_clawback transaction kind mismatch".to_string(),
                ));
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            if asset.issuer != operation.issuer {
                return Err((
                    "asset_issuer_mismatch",
                    "asset_clawback issuer does not match asset issuer".to_string(),
                ));
            }
            let gate_active = compatibility.asset_gate_v1_active(block_height);
            let has_owned = !operation.owned_inputs.is_empty();
            if has_owned && (!cfg!(feature = "new-devnet-accounts") || genesis.root_account_hash.is_none()) {
                return Err(("clawback_target_mismatch", "owned inputs require the account profile".into()));
            }
            let has_extended_targets = has_owned || !operation.offer_ids.is_empty()
                || !operation.escrow_ids.is_empty() || operation.include_bridge_hold;
            if gate_active || has_owned {
                match asset_gate(
                    ledger,
                    &asset,
                    Some(&operation.owner),
                    None,
                    AssetMovementOpKind::AssetClawback,
                    block_height,
                ) {
                    AssetGateOutcome::Allow => {}
                    AssetGateOutcome::AllowReturnOnly => {}
                    AssetGateOutcome::RouteToHold { reason_code } => {
                        return Err((
                            reason_code,
                            "asset_clawback rejected by asset_gate".to_string(),
                        ));
                    }
                    AssetGateOutcome::Reject { code, message } => return Err((code, message)),
                }
                let target_count = operation
                    .offer_ids
                    .len()
                    .saturating_add(operation.escrow_ids.len())
                    .saturating_add(operation.owned_inputs.len())
                    .saturating_add(usize::from(operation.include_bridge_hold));
                if target_count > postfiat_types::MAX_CLAWBACK_LOCKED_TARGETS {
                    return Err((
                        "clawback_target_limit_exceeded",
                        format!(
                            "asset_clawback locked target count exceeds {}",
                            postfiat_types::MAX_CLAWBACK_LOCKED_TARGETS
                        ),
                    ));
                }
                // Pre-validate all listed offer and escrow targets before mutating state.
                let mut offer_indices = Vec::with_capacity(operation.offer_ids.len());
                for offer_id in &operation.offer_ids {
                    let Some(idx) = offer_index(ledger, offer_id) else {
                        return Err((
                            "clawback_target_mismatch",
                            format!("clawback offer `{offer_id}` does not exist"),
                        ));
                    };
                    let offer = &ledger.offers[idx];
                    if offer.owner != operation.owner
                        || offer.state != OFFER_STATE_OPEN
                        || offer.taker_gets_asset_id != operation.asset_id
                    {
                        return Err((
                            "clawback_target_mismatch",
                            format!(
                                "clawback offer `{offer_id}` does not match owner, open state, or asset"
                            ),
                        ));
                    }
                    offer_indices.push(idx);
                }
                let mut escrow_indices = Vec::with_capacity(operation.escrow_ids.len());
                for escrow_id in &operation.escrow_ids {
                    let Some(idx) = escrow_index(ledger, escrow_id) else {
                        return Err((
                            "clawback_target_mismatch",
                            format!("clawback escrow `{escrow_id}` does not exist"),
                        ));
                    };
                    let escrow = &ledger.escrows[idx];
                    if escrow.owner != operation.owner
                        || escrow.state != ESCROW_STATE_OPEN
                        || escrow.asset_id != operation.asset_id
                    {
                        return Err((
                            "clawback_target_mismatch",
                            format!(
                                "clawback escrow `{escrow_id}` does not match owner, open state, or asset"
                            ),
                        ));
                    }
                    escrow_indices.push(idx);
                }
                for input in &operation.owned_inputs {
                    let matching = ledger.owned_objects.iter().any(|object| {
                        object.id == input.id && object.version == input.version
                            && object.asset == operation.asset_id
                            && object.owner_address.as_ref() == Some(&operation.owner)
                    });
                    if !matching || owned_version_reserved(ledger, input) {
                        return Err(("clawback_target_mismatch", "owned input is absent, reserved or has different terms".into()));
                    }
                }
                // Deterministic sweep order:
                // 1) Free trustline balance
                // 2) Aggregated bridge hold (if `include_bridge_hold`)
                // 3) Listed open offers (canceling & refunding PFT reserve to owner)
                // 4) Listed open escrows (marking canceled)
                let mut remaining = operation.amount;
                if let Some(index) = trustline_index(ledger, &operation.owner, &operation.asset_id)
                {
                    let take = remaining.min(ledger.trustlines[index].balance);
                    ledger.trustlines[index].balance -= take;
                    remaining -= take;
                }
                if remaining > 0 && operation.include_bridge_hold {
                    let hold_key =
                        postfiat_types::asset_bridge_hold_key(&operation.asset_id, &operation.owner);
                    if let Some(hold) = ledger.asset_bridge_holds.get_mut(&hold_key) {
                        let take = remaining.min(hold.amount);
                        hold.amount -= take;
                        hold.last_updated_height = block_height;
                        remaining -= take;
                        if hold.amount == 0 {
                            ledger.asset_bridge_holds.remove(&hold_key);
                        }
                    }
                }
                for idx in offer_indices {
                    if remaining == 0 {
                        break;
                    }
                    let locked = ledger.offers[idx].taker_gets_amount_remaining;
                    let reserve = ledger.offers[idx].reserve_paid;
                    let take = remaining.min(locked);
                    let leftover = locked - take;
                    remaining -= take;
                    ledger.offers[idx].taker_gets_amount_remaining = 0;
                    ledger.offers[idx].taker_pays_amount_remaining = 0;
                    ledger.offers[idx].state = OFFER_STATE_CANCELED.to_string();
                    ledger.offers[idx].reserve_paid = 0;
                    refund_offer_reserve(ledger, &operation.owner, reserve)?;
                    if leftover > 0 {
                        let line_idx = issued_asset_credit_recipient_line_index_gated(
                            ledger,
                            &asset,
                            &operation.owner,
                            leftover,
                            "asset_clawback offer leftover",
                        )?;
                        let after = ledger.trustlines[line_idx]
                            .balance
                            .checked_add(leftover)
                            .ok_or_else(|| {
                                (
                                    "issued_balance_overflow",
                                    "clawback offer leftover overflow".to_string(),
                                )
                            })?;
                        let reserved = issued_asset_reserved_total_for_account(
                            ledger,
                            &operation.owner,
                            &operation.asset_id,
                            None,
                            None,
                        )?;
                        let required = after.checked_add(reserved).ok_or_else(|| {
                            (
                                "issued_balance_overflow",
                                "clawback offer leftover reservation overflow".to_string(),
                            )
                        })?;
                        apply_prepared_issued_asset_credit(ledger, line_idx, after, required);
                    }
                }
                for idx in escrow_indices {
                    if remaining == 0 {
                        break;
                    }
                    let locked = ledger.escrows[idx].amount;
                    let take = remaining.min(locked);
                    let leftover = locked - take;
                    remaining -= take;
                    ledger.escrows[idx].state = ESCROW_STATE_CANCELED.to_string();
                    if leftover > 0 {
                        let line_idx = issued_asset_credit_recipient_line_index_gated(
                            ledger,
                            &asset,
                            &operation.owner,
                            leftover,
                            "asset_clawback escrow leftover",
                        )?;
                        let after = ledger.trustlines[line_idx]
                            .balance
                            .checked_add(leftover)
                            .ok_or_else(|| {
                                (
                                    "issued_balance_overflow",
                                    "clawback escrow leftover overflow".to_string(),
                                )
                            })?;
                        let reserved = issued_asset_reserved_total_for_account(
                            ledger,
                            &operation.owner,
                            &operation.asset_id,
                            None,
                            None,
                        )?;
                        let required = after.checked_add(reserved).ok_or_else(|| {
                            (
                                "issued_balance_overflow",
                                "clawback escrow leftover reservation overflow".to_string(),
                            )
                        })?;
                        apply_prepared_issued_asset_credit(ledger, line_idx, after, required);
                    }
                }
                // Sweep the explicitly signed versions after the ordinary custody targets.
                for input in &operation.owned_inputs {
                    if remaining == 0 { break; }
                    let index = ledger.owned_objects.iter().position(|object| object.id == input.id)
                        .ok_or_else(|| ("clawback_target_mismatch", "owned input was already consumed".to_owned()))?;
                    let object = &mut ledger.owned_objects[index];
                    if object.value <= remaining {
                        remaining -= object.value;
                        ledger.owned_objects.remove(index);
                    } else {
                        object.version = object.version.checked_add(1).ok_or_else(||
                            ("clawback_target_mismatch", "owned input version exhausted".to_owned()))?;
                        object.value -= remaining;
                        remaining = 0;
                    }
                }
                if remaining > 0 {
                    return Err((
                        "insufficient_clawback_balance",
                        "reachable balance across free line and listed targets is below clawback amount"
                            .to_string(),
                    ));
                }
                auto_prune_empty_implicit_trustline(ledger, &operation.owner, &operation.asset_id)?;
                return Ok(());
            }
            if has_extended_targets {
                return Err((
                    "asset_gate_not_active",
                    format!(
                        "extended asset_clawback targets are not active at block height {block_height}"
                    ),
                ));
            }
            if !asset.clawback_enabled {
                return Err((
                    "clawback_not_enabled",
                    "asset policy does not allow issuer clawback".to_string(),
                ));
            }
            let index = trustline_index(ledger, &operation.owner, &operation.asset_id).ok_or_else(
                || {
                    (
                        "missing_trustline",
                        "asset_clawback owner has no trustline for asset".to_string(),
                    )
                },
            )?;
            if ledger.trustlines[index].balance < operation.amount {
                return Err((
                    "insufficient_issued_balance",
                    "asset_clawback amount exceeds trustline balance".to_string(),
                ));
            }
            ledger.trustlines[index].balance -= operation.amount;
            Ok(())
        }
        AssetTransactionOperation::NavAssetRegister(operation) => {
            if transaction.unsigned.transaction_kind != NAV_ASSET_REGISTER_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_asset_register transaction kind mismatch".to_string(),
                ));
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            if asset.issuer != operation.issuer {
                return Err((
                    "asset_issuer_mismatch",
                    "nav_asset_register issuer does not match issued asset issuer".to_string(),
                ));
            }
            if genesis.nav_reserve_route(&operation.asset_id)
                .is_some_and(|route| route.proof_profile != operation.proof_profile)
            {
                return Err(("nav_source_policy_mismatch", "NAV reserve route fixes the proof profile".into()));
            }
            if compatibility.bridge_verification_rules_active(block_height)
                && is_nav_profile_id_shaped(&operation.proof_profile)
            {
                let profile = ledger
                    .nav_proof_profile(&operation.proof_profile)
                    .ok_or_else(|| {
                        (
                            "unknown_nav_profile",
                            "nav_asset_register proof_profile is profile-id shaped but no such profile is registered"
                                .to_string(),
                        )
                    })?;
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_MULTI_FETCH
                    && profile
                        .source_class
                        .starts_with(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
                    && profile.bridge_observer_min_confirmations == 0
                {
                    return Err((
                        "vault_bridge_observer_policy_not_configured",
                        "active bridge verification rules forbid binding a vault-bridge asset to a multi-fetch profile without an explicit observer confirmation minimum"
                            .to_string(),
                    ));
                }
            }
            if ledger.nav_asset(&operation.asset_id).is_some() {
                if is_nav_profile_id_shaped(&operation.proof_profile)
                    && ledger.nav_proof_profile(&operation.proof_profile).is_none()
                {
                    return Err((
                        "unknown_nav_profile",
                        "nav_asset_register proof_profile is profile-id shaped but no such profile is registered".to_string(),
                    ));
                }
                let existing = ledger
                    .nav_asset_mut(&operation.asset_id)
                    .expect("nav asset exists");
                if existing.issuer != operation.issuer {
                    return Err((
                        "duplicate_nav_asset",
                        format!("nav asset `{}` already exists", operation.asset_id),
                    ));
                }
                existing.reserve_operator = operation.reserve_operator.clone();
                existing.proof_profile = operation.proof_profile.clone();
                existing.valuation_unit = operation.valuation_unit.clone();
                existing.redemption_account = operation.redemption_account.clone();
                return Ok(());
            }
            if is_nav_profile_id_shaped(&operation.proof_profile)
                && ledger.nav_proof_profile(&operation.proof_profile).is_none()
            {
                return Err((
                    "unknown_nav_profile",
                    "nav_asset_register proof_profile is profile-id shaped but no such profile is registered".to_string(),
                ));
            }
            let nav_asset = NavTrackedAsset::new(
                operation.asset_id.clone(),
                operation.issuer.clone(),
                operation.reserve_operator.clone(),
                operation.proof_profile.clone(),
                operation.valuation_unit.clone(),
                operation.redemption_account.clone(),
            )
            .map_err(|error| ("bad_nav_asset", error))?;
            ledger.nav_assets.push(nav_asset);
            Ok(())
        }
        AssetTransactionOperation::NavReserveSubmit(operation) => {
            if transaction.unsigned.transaction_kind != NAV_RESERVE_SUBMIT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_reserve_submit transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            let nav_asset_definition = ledger.asset_definition(&operation.asset_id).ok_or_else(|| {
                (
                    "missing_asset",
                    format!("asset `{}` does not exist", operation.asset_id),
                )
            })?;
            let nav_unit_scale = 10_u128
                .checked_pow(nav_asset_definition.precision.into())
                .ok_or_else(|| {
                    (
                        "bad_nav_asset_precision",
                        "nav asset precision scale would overflow".to_string(),
                    )
                })?;
            validate_nav_reserve_collateralization_with_unit_scale(
                operation.verified_net_assets,
                operation.circulating_supply,
                operation.nav_per_unit,
                nav_unit_scale,
            )
            .map_err(|error| ("nav_reserve_undercollateralized", error))?;
            if nav_asset.issuer != operation.issuer {
                return Err((
                    "nav_issuer_mismatch",
                    "nav_reserve_submit issuer does not match nav asset issuer".to_string(),
                ));
            }
            if operation.submitter != nav_asset.reserve_operator && operation.submitter != nav_asset.issuer {
                return Err((
                    "unauthorized_nav_submitter",
                    "nav reserve submitter must be issuer or reserve operator".to_string(),
                ));
            }
            if operation.proof_profile != nav_asset.proof_profile {
                return Err((
                    "proof_profile_mismatch",
                    "nav reserve proof profile does not match nav asset".to_string(),
                ));
            }
            if operation.epoch <= nav_asset.finalized_epoch {
                return Err((
                    "stale_nav_epoch",
                    "nav reserve epoch must be greater than finalized epoch".to_string(),
                ));
            }
            if ledger
                .nav_reserve_packet(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .is_some()
            {
                return Err((
                    "duplicate_nav_reserve_packet",
                    "nav reserve packet already exists".to_string(),
                ));
            }
            let profile = nav_profile_for_asset(prior, &nav_asset);
            // Registration is issuer-controlled. A genesis route pins the actual
            // profile and cannot be bypassed by switching to a legacy verifier.
            let route = genesis.nav_reserve_route(&operation.asset_id);
            let reserve_v1 = profile
                .as_ref()
                .is_some_and(|p| p.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1);
            if (genesis
                .nav_authentication_height
                .is_some_and(|h| block_height >= h)
                && (route.is_none() || nav_gate.is_none() || !reserve_v1))
                || route.is_some_and(|r| r.proof_profile != operation.proof_profile || !reserve_v1)
                || (!genesis.nav_reserve_routes.is_empty() && reserve_v1 && (route.is_none() || nav_gate.is_none()))
                || (route.is_none() && !operation.source_provenance.is_empty())
            {
                return Err(("nav_source_policy_mismatch", "NAV reserve route or overlay gate mismatch".into()));
            }
            let mut decoded_reserve_public_values = None;
            let mut reserve_overlay_value = 0_u64;
            let mut cutoff_snapshot = None;
            if let Some(profile) = profile {
                let mut check_proof = |kind| {
                    let proof = ReserveProof { profile, operation, kind };
                    if compatibility.fee_schedule_v1_active(block_height) {
                        *reserve_proof = Some(proof);
                        Ok(())
                    } else {
                        proof.verify()
                    }
                };
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_MULTI_FETCH
                    && operation.reserve_accounts.is_empty()
                {
                    return Err((
                        "missing_reserve_accounts",
                        "multi-fetch nav profile requires declared external reserve accounts".to_string(),
                    ));
                }
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT {
                    if operation.reserve_accounts.is_empty() {
                        return Err((
                            "missing_reserve_accounts",
                            "ledger-transparent nav profile requires reserve_accounts".to_string(),
                        ));
                    }
                    let mut reserve_sum: u64 = 0;
                    for account_address in &operation.reserve_accounts {
                        let account = ledger.account(account_address).ok_or_else(|| {
                            (
                                "missing_reserve_account",
                                format!(
                                    "nav reserve account `{account_address}` does not exist on ledger"
                                ),
                            )
                        })?;
                        reserve_sum =
                            reserve_sum.checked_add(account.balance).ok_or_else(|| {
                                (
                                    "reserve_sum_overflow",
                                    "nav reserve account balances overflow".to_string(),
                                )
                            })?;
                    }
                    if reserve_sum != operation.verified_net_assets {
                        return Err((
                            "reserve_sum_mismatch",
                            format!(
                                "ledger-transparent reserve sum {reserve_sum} does not equal verified_net_assets {}",
                                operation.verified_net_assets
                            ),
                        ));
                    }
                }
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_GROTH16 && nav_gate.is_some() {
                    check_proof(NAV_PROFILE_VERIFIER_SP1_GROTH16)?;
                    validate_aggregate_values(
                        profile,
                        operation.verified_net_assets,
                        &operation.sp1_public_values,
                        NavSp1VerifyOptions::strict(),
                    )
                    .map_err(|e| (e.code(), e.message()))?;
                    if operation.source_root
                        != hash_hex(
                            "postfiat.nav_sp1_public_values.v1",
                            &operation.sp1_public_values,
                        )
                    {
                        return Err((
                            "nav_subscription_source_root_mismatch",
                            "aggregate proof root mismatch".into(),
                        ));
                    }
                } else if profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_GROTH16 {
                    let strict_valuation_scale = compatibility
                        .navcoin_valuation_scale_v1_active_for_genesis(genesis, block_height);
                    let overlay = nav_subscription_reserve_overlay_with_mode(
                        ledger,
                        &nav_asset,
                        strict_valuation_scale,
                    )?;
                    let verified_net_assets_for_sp1 = if let Some(overlay) = overlay.as_ref() {
                        operation
                            .verified_net_assets
                            .checked_sub(overlay.value_nav_units)
                            .ok_or_else(|| {
                                (
                                    "nav_subscription_overlay_exceeds_assets",
                                    "nav subscription overlay exceeds submitted verified_net_assets"
                                        .to_string(),
                                )
                            })?
                    } else {
                        operation.verified_net_assets
                    };
                    check_proof(NAV_PROFILE_VERIFIER_SP1_GROTH16)?;
                    let decoded = match validate_aggregate_values(
                        profile,
                        verified_net_assets_for_sp1,
                        &operation.sp1_public_values,
                        NavSp1VerifyOptions {
                            allow_legacy_cash_omitted_verified_net_assets:
                                compatibility.allow_legacy_cash_omitted_sp1_verified_net_assets,
                        },
                    ) {
                        Ok(decoded) => decoded,
                        Err(error) => return Err((error.code(), error.message())),
                    };
                    if let Some(overlay) = overlay {
                        let expected_source_root = nav_sp1_subscription_source_root(
                            &nav_asset,
                            profile,
                            &decoded,
                            &operation.sp1_public_values,
                            &overlay,
                        )?;
                        if operation.source_root != expected_source_root
                            && !compatibility.allow_legacy_nav_subscription_source_root
                        {
                            return Err((
                                "nav_subscription_source_root_mismatch",
                                "sp1-groth16 nav reserve packet source_root must match the SP1 base proof plus retired vault bridge subscription allocations"
                                    .to_string(),
                            ));
                        }
                    }
                }
                if let Some(gate) = nav_gate
                    .filter(|_| profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1)
                {
                    if operation.sp1_public_values.len() != postfiat_types::NAV_RESERVE_PUBLIC_VALUES_V1_BYTES {
                        let error = NavSp1VerifyError::PublicValuesDecode;
                        return Err((error.code(), error.message()));
                    }
                    check_proof(NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1)?;
                    let values = decode_nav_v2(&operation.sp1_public_values)
                        .map_err(|error| (error.code(), error.message()))?;
                    let (values, snapshot) = nav_overlay::bind_submission(
                        ledger,
                        genesis,
                        &nav_asset,
                        profile,
                        operation,
                        block_height,
                        gate,
                        values,
                    )?;
                    reserve_overlay_value = snapshot.overlay_value;
                    decoded_reserve_public_values = Some(values);
                    cutoff_snapshot = Some(snapshot);
                } else if profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1 {
                    let strict_valuation_scale = compatibility
                        .navcoin_valuation_scale_v1_active_for_genesis(genesis, block_height);
                    let overlay = nav_subscription_reserve_overlay_with_mode(
                        ledger,
                        &nav_asset,
                        strict_valuation_scale,
                    )?;
                    let proof_verified_net_assets = if let Some(overlay) = overlay.as_ref() {
                        operation
                            .verified_net_assets
                            .checked_sub(overlay.value_nav_units)
                            .ok_or_else(|| {
                                (
                                    "nav_subscription_overlay_exceeds_assets",
                                    "nav subscription overlay exceeds submitted verified_net_assets"
                                        .to_string(),
                                )
                            })?
                    } else {
                        operation.verified_net_assets
                    };
                    let expected_genesis_hash = genesis_hash(genesis);
                    let context = NavReserveVerifyContext {
                        pftl_genesis_hash: &expected_genesis_hash,
                        nav_asset_id: &operation.asset_id,
                        proof_profile_id: &operation.proof_profile,
                        valuation_policy_hash: &profile.valuation_policy_hash,
                        source_manifest_hash: &profile.source_manifest_hash,
                        valuation_unit_id: &profile.valuation_unit_id,
                        observation_epoch: operation.epoch,
                        current_height: block_height,
                        expected_proof_net_assets: proof_verified_net_assets,
                        packet_source_root: &operation.source_root,
                        packet_attestor_root: &operation.attestor_root,
                        subscription_overlay_source_root: overlay
                            .as_ref()
                            .map(|value| value.source_root.as_str()),
                        subscription_overlay_value: overlay
                            .as_ref()
                            .map_or(0, |value| value.value_nav_units),
                    };
                    check_proof(NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1)?;
                    let decoded = decode_nav_v2(&operation.sp1_public_values)
                        .map_err(|error| (error.code(), error.message()))?;
                    validate_nav_reserve_public_values_context(profile, &decoded, &context)
                        .map_err(|error| (error.code(), error.message()))?;
                    if !compatibility.fee_schedule_v1_active(block_height) {
                        check_reserve_nav_floor(operation, nav_unit_scale)?;
                    }
                    reserve_overlay_value = context.subscription_overlay_value;
                    decoded_reserve_public_values = Some(decoded);
                }
                if profile.source_class.starts_with(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX) {
                    validate_vault_bridge_reserve_packet_fields(ledger, &nav_asset, profile, operation, compatibility)?;
                }
            }
            let mut packet = NavReservePacket::new(
                operation.asset_id.clone(),
                operation.issuer.clone(),
                operation.submitter.clone(),
                operation.epoch,
                operation.nav_per_unit,
                operation.circulating_supply,
                operation.verified_net_assets,
                operation.proof_profile.clone(),
                operation.source_root.clone(),
                operation.attestor_root.clone(),
                operation.reserve_packet_hash.clone(),
            )
            .map_err(|error| ("bad_nav_reserve_packet", error))?;
            if profile.is_some() {
                packet.submitted_at_height = block_height;
            }
            packet.reserve_accounts = operation.reserve_accounts.clone();
            packet.sp1_proof_bytes = operation.sp1_proof_bytes.clone();
            packet.sp1_public_values = operation.sp1_public_values.clone();
            if let Some(values) = decoded_reserve_public_values {
                nav_overlay::bind_packet(&mut packet, values, reserve_overlay_value);
                packet
                    .validate()
                    .map_err(|error| ("bad_nav_reserve_packet", error))?;
            }
            if let Some(snapshot) = cutoff_snapshot {
                packet.cutoff_snapshot_id = Some(snapshot.snapshot_id.clone());
                ledger.nav_cutoff.insert(packet.packet_id.clone(), snapshot);
            }
            ledger.nav_reserve_packets.push(packet);
            Ok(())
        }
        AssetTransactionOperation::NavReserveChallenge(operation) => {
            if transaction.unsigned.transaction_kind != NAV_RESERVE_CHALLENGE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_reserve_challenge transaction kind mismatch".to_string(),
                ));
            }
            let packet = ledger
                .nav_reserve_packet_mut(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .ok_or_else(|| {
                    (
                        "missing_nav_reserve_packet",
                        "nav reserve challenge references missing reserve packet".to_string(),
                    )
                })?;
            if packet.state == NAV_RESERVE_STATE_FINALIZED {
                return Err((
                    "finalized_nav_packet",
                    "finalized nav reserve packet is not challengeable in this path".to_string(),
                ));
            }
            if packet.state == NAV_RESERVE_STATE_CHALLENGED {
                return Err((
                    "nav_packet_already_challenged",
                    "nav reserve packet is already challenged".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    "nav reserve challenge references missing nav asset".to_string(),
                )
            })?;
            let profile = nav_profile_for_asset(ledger, &nav_asset).cloned();
            if let Some(profile) = &profile {
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_LEDGER_TRANSPARENT {
                    return Err((
                        "nav_packet_consensus_verified",
                        "ledger-transparent packets are verified by consensus at submit and are not challengeable".to_string(),
                    ));
                }
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_GROTH16 {
                    return Err((
                        "nav_packet_consensus_verified",
                        "sp1-groth16 packets are cryptographically verified at submit and are not challengeable".to_string(),
                    ));
                }
                if nav_gate.is_some()
                    && profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1
                {
                    return Err((
                        "nav_packet_consensus_verified",
                        "reserve proof was verified at submission".into(),
                    ));
                }
                if operation.bond < profile.min_challenge_bond {
                    return Err((
                        "challenge_bond_too_low",
                        format!(
                            "challenge bond {} is below profile minimum {}",
                            operation.bond, profile.min_challenge_bond
                        ),
                    ));
                }
            }
            if operation.bond > 0 {
                let challenger_account = ledger
                    .account_mut(&operation.challenger)
                    .ok_or_else(|| {
                        (
                            "missing_challenger_account",
                            "nav reserve challenger account does not exist".to_string(),
                        )
                    })?;
                let balance_after =
                    challenger_account.balance.checked_sub(operation.bond).ok_or_else(|| {
                        (
                            "insufficient_funds",
                            "challenger balance is too low for challenge bond".to_string(),
                        )
                    })?;
                if let Some(message) =
                    account_reserve_violation(&operation.challenger, balance_after)
                {
                    return Err(("below_account_reserve", message));
                }
                challenger_account.balance = balance_after;
            }
            let packet = ledger
                .nav_reserve_packet_mut(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .ok_or_else(|| {
                    (
                        "missing_nav_reserve_packet",
                        "nav reserve packet disappeared during challenge".to_string(),
                    )
                })?;
            packet.state = NAV_RESERVE_STATE_CHALLENGED.to_string();
            packet.challenge_hash = operation.challenge_hash.clone();
            packet.challenger = operation.challenger.clone();
            packet.challenge_bond = operation.bond;
            let nav_asset = ledger
                .nav_asset_mut(&operation.asset_id)
                .ok_or_else(|| {
                    (
                        "missing_nav_asset",
                        "nav reserve challenge references missing nav asset".to_string(),
                    )
                })?;
            nav_asset.halted = true;
            nav_asset.halt_reason = "reserve_packet_challenged".to_string();
            Ok(())
        }
        AssetTransactionOperation::NavEpochFinalize(operation) => {
            if transaction.unsigned.transaction_kind != NAV_EPOCH_FINALIZE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_epoch_finalize transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            if nav_asset.issuer != operation.issuer {
                return Err((
                    "nav_issuer_mismatch",
                    "nav_epoch_finalize issuer does not match nav asset issuer".to_string(),
                ));
            }
            let packet = ledger
                .nav_reserve_packet_mut(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .ok_or_else(|| {
                    (
                        "missing_nav_reserve_packet",
                        "nav epoch finalize references missing reserve packet".to_string(),
                    )
                })?;
            if packet.state != NAV_RESERVE_STATE_SUBMITTED {
                return Err((
                    "nav_packet_not_submitted",
                    "nav epoch finalize requires a submitted reserve packet".to_string(),
                ));
            }
            if packet.issuer != operation.issuer {
                return Err((
                    "nav_packet_issuer_mismatch",
                    "nav reserve packet issuer does not match finalize issuer".to_string(),
                ));
            }
            let packet_nav_per_unit = packet.nav_per_unit;
            let mut packet_circulating_supply = packet.circulating_supply;
            let snapshot_id = packet.cutoff_snapshot_id.clone();
            let packet_id = packet.packet_id.clone();
            let packet_submitted_at_height = packet.submitted_at_height;
            let profile = nav_profile_for_asset(ledger, &nav_asset).cloned();
            if let Some(profile) = &profile {
                if nav_gate.is_some_and(|gate| packet_submitted_at_height < gate)
                    && profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1
                {
                    return Err((
                        "nav_overlay_resubmit_required",
                        "pre-activation SP1 packet must be resubmitted".into(),
                    ));
                }
                if packet_submitted_at_height > 0 {
                    let challenge_deadline = packet_submitted_at_height
                        .saturating_add(profile.challenge_window_blocks);
                    if profile.challenge_window_blocks > 0
                        && block_height < challenge_deadline
                    {
                        return Err((
                            "nav_challenge_window_open",
                            format!(
                                "nav epoch finalize before challenge window closes at height {}",
                                challenge_deadline
                            ),
                        ));
                    }
                    if profile.max_snapshot_age_blocks > 0
                        && block_height
                            > packet_submitted_at_height
                                .saturating_add(profile.max_snapshot_age_blocks)
                    {
                        return Err((
                            "stale_nav_reserve_packet",
                            "nav reserve packet is older than the profile's max snapshot age".to_string(),
                        ));
                    }
                }
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_MULTI_FETCH {
                    let packet_ref = ledger
                        .nav_reserve_packet(
                            &operation.asset_id,
                            operation.epoch,
                            &operation.reserve_packet_hash,
                        )
                        .ok_or_else(|| {
                            (
                                "missing_nav_reserve_packet",
                                "nav reserve packet disappeared during finalize".to_string(),
                            )
                        })?;
                    let fail_count = packet_ref
                        .attestations
                        .iter()
                        .filter(|attestation| !attestation.pass)
                        .count() as u64;
                    if fail_count > 0 {
                        return Err((
                            "nav_failed_attestations_present",
                            format!(
                                "nav reserve packet has {fail_count} failing attestation(s); supersede the packet instead of finalizing"
                            ),
                        ));
                    }
                    let pass_count = packet_ref
                        .attestations
                        .iter()
                        .filter(|attestation| attestation.pass)
                        .count() as u64;
                    if pass_count < profile.min_attestations {
                        return Err((
                            "nav_attestation_quorum_not_met",
                            format!(
                                "nav reserve packet has {pass_count} pass attestation(s); profile requires {}",
                                profile.min_attestations
                            ),
                        ));
                    }
                }
            }
            if let (Some(gate), Some(profile)) = (nav_gate, profile.as_ref()) {
                if profile.verifier_kind == NAV_PROFILE_VERIFIER_SP1_NAV_RESERVE_V1 {
                    packet_circulating_supply = nav_overlay::finalize(
                        ledger,
                        &nav_asset,
                        profile,
                        &packet_id,
                        block_height,
                        gate,
                        orchard_balances,
                    )?;
                }
            }
            let packet = ledger
                .nav_reserve_packet_mut(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .ok_or_else(|| {
                    (
                        "missing_nav_reserve_packet",
                        "nav reserve packet disappeared during finalize".to_string(),
                    )
                })?;
            packet.state = NAV_RESERVE_STATE_FINALIZED.to_string();
            resolve_nav_challenge_bonds(
                ledger,
                &operation.asset_id,
                operation.epoch,
                &operation.reserve_packet_hash,
            )?;
            let is_vault_bridge_profile = profile
                .as_ref()
                .is_some_and(|profile| {
                    profile
                        .source_class
                        .starts_with(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
                });
            {
                let nav_asset = ledger.nav_asset_mut(&operation.asset_id).ok_or_else(|| {
                    (
                        "missing_nav_asset",
                        "nav asset disappeared during finalize".to_string(),
                    )
                })?;
                if operation.epoch <= nav_asset.finalized_epoch {
                    return Err((
                        "stale_nav_epoch",
                        "nav epoch must be greater than finalized epoch".to_string(),
                    ));
                }
                nav_asset.finalized_epoch = operation.epoch;
                nav_asset.nav_per_unit = packet_nav_per_unit;
                nav_asset.circulating_supply = packet_circulating_supply;
                nav_asset.active_cutoff_snapshot_id = snapshot_id;
                nav_asset.finalized_reserve_packet_hash = operation.reserve_packet_hash.clone();
                nav_asset.halted = false;
                nav_asset.halt_reason.clear();
                nav_asset.finalized_at_height = block_height;
            }
            if is_vault_bridge_profile {
                for bucket in ledger
                    .vault_bridge_bucket_states
                    .iter_mut()
                    .filter(|bucket| bucket.asset_id == operation.asset_id)
                {
                    bucket.last_packet_epoch = operation.epoch;
                    bucket.last_updated_height = block_height;
                    bucket
                        .validate()
                        .map_err(|error| ("bad_vault_bridge_bucket", error))?;
                }
            }
            Ok(())
        }
        AssetTransactionOperation::MarketOpsPolicyRegister(operation) => {
            if transaction.unsigned.transaction_kind != MARKET_OPS_POLICY_REGISTER_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "market_ops_policy_register transaction kind mismatch".to_string(),
                ));
            }
            operation
                .policy
                .validate()
                .map_err(|error| ("bad_market_ops_policy", error))?;
            let nav_asset = ledger.nav_asset(&operation.asset_id).ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            if nav_asset.issuer != operation.issuer {
                return Err((
                    "nav_issuer_mismatch",
                    "market_ops_policy_register issuer does not match nav asset issuer"
                        .to_string(),
                ));
            }
            if ledger
                .market_ops_policies
                .iter()
                .any(|policy| policy == &operation.policy)
            {
                return Err((
                    "duplicate_market_ops_policy",
                    "market ops policy is already registered".to_string(),
                ));
            }
            ledger.market_ops_policies.push(operation.policy.clone());
            Ok(())
        }
        AssetTransactionOperation::MarketOpsFinalize(operation) => {
            if transaction.unsigned.transaction_kind != MARKET_OPS_FINALIZE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "market_ops_finalize transaction kind mismatch".to_string(),
                ));
            }
            finalize_market_ops_envelope(ledger, operation, block_height, compatibility)
        }
        AssetTransactionOperation::FxFixRegisterV1(operation) => {
            if transaction.unsigned.transaction_kind != FX_FIX_REGISTER_TRANSACTION_KIND_V1 {
                return Err((
                    "wrong_transaction_kind",
                    "fx_fix_register_v1 transaction kind mismatch".to_string(),
                ));
            }
            operation
                .packet
                .validate()
                .map_err(|error| ("bad_fx_fix_packet", error))?;
            if ledger.asset_definition(&operation.packet.base_asset_id).is_none()
                || ledger
                    .asset_definition(&operation.packet.quote_asset_id)
                    .is_none()
            {
                return Err((
                    "fx_fix_asset_missing",
                    "fx fix packet must reference two registered issued assets".to_string(),
                ));
            }
            if ledger.fx_fix_states.len() >= MAX_FX_FIX_STATES {
                return Err((
                    "fx_fix_state_limit_reached",
                    format!("fx fix state limit {MAX_FX_FIX_STATES} reached"),
                ));
            }
            if ledger
                .fx_fix_states
                .iter()
                .any(|state| state.packet.packet_hash == operation.packet.packet_hash)
            {
                return Err((
                    "duplicate_fx_fix_packet",
                    "fx fix packet is already registered".to_string(),
                ));
            }
            if ledger.fx_fix_states.iter().any(|state| {
                state.packet.operator == operation.operator
                    && state.packet.base_asset_id == operation.packet.base_asset_id
                    && state.packet.quote_asset_id == operation.packet.quote_asset_id
                    && state.packet.epoch == operation.packet.epoch
            }) {
                return Err((
                    "duplicate_fx_fix_epoch",
                    "operator already registered this pair and fix epoch".to_string(),
                ));
            }
            if let Some(previous_fix_hash) = operation.packet.previous_fix_hash.as_deref() {
                let previous = ledger
                    .fx_fix_states
                    .iter()
                    .find(|state| state.packet.packet_hash == previous_fix_hash)
                    .ok_or_else(|| {
                        (
                            "fx_fix_previous_missing",
                            "fx fix packet predecessor is not registered".to_string(),
                        )
                    })?;
                if previous.packet.operator != operation.operator
                    || previous.packet.base_asset_id != operation.packet.base_asset_id
                    || previous.packet.quote_asset_id != operation.packet.quote_asset_id
                    || previous.packet.epoch.checked_add(1) != Some(operation.packet.epoch)
                {
                    return Err((
                        "fx_fix_previous_mismatch",
                        "fx fix predecessor must be the immediately prior epoch for the same operator and asset pair"
                            .to_string(),
                    ));
                }
            }
            let capacity_base_scaled = u128::from(operation.packet.capacity_base_atoms)
                .checked_mul(u128::from(operation.packet.ratio_numerator))
                .ok_or_else(|| {
                    (
                        "fx_fix_capacity_overflow",
                        "fx fix base capacity ratio product overflowed".to_string(),
                    )
                })?;
            let capacity_quote_scaled = u128::from(operation.packet.capacity_quote_atoms)
                .checked_mul(u128::from(operation.packet.ratio_denominator))
                .ok_or_else(|| {
                    (
                        "fx_fix_capacity_overflow",
                        "fx fix quote capacity ratio product overflowed".to_string(),
                    )
                })?;
            if capacity_base_scaled != capacity_quote_scaled {
                return Err((
                    "fx_fix_capacity_ratio_mismatch",
                    "fx fix public capacities do not satisfy the registered ratio".to_string(),
                ));
            }
            let state = FxFixStateV1 {
                packet: operation.packet.clone(),
                paused: false,
                fill_count: 0,
                registered_at_height: block_height,
                last_updated_height: block_height,
            };
            state
                .validate()
                .map_err(|error| ("bad_fx_fix_state", error))?;
            ledger.fx_fix_states.push(state);
            Ok(())
        }
        AssetTransactionOperation::FxFixPauseV1(operation) => {
            if transaction.unsigned.transaction_kind != FX_FIX_PAUSE_TRANSACTION_KIND_V1 {
                return Err((
                    "wrong_transaction_kind",
                    "fx_fix_pause_v1 transaction kind mismatch".to_string(),
                ));
            }
            let state = ledger
                .fx_fix_states
                .iter_mut()
                .find(|state| state.packet.packet_hash == operation.fix_packet_hash)
                .ok_or_else(|| {
                    (
                        "fx_fix_packet_missing",
                        "fx fix packet is not registered".to_string(),
                    )
                })?;
            if state.packet.operator != operation.operator {
                return Err((
                    "fx_fix_operator_mismatch",
                    "fx fix pause operator does not match packet operator".to_string(),
                ));
            }
            state.paused = operation.paused;
            state.last_updated_height = block_height;
            state
                .validate()
                .map_err(|error| ("bad_fx_fix_state", error))?;
            Ok(())
        }
        AssetTransactionOperation::FxFixReservationCreateV1(operation) => {
            if transaction.unsigned.transaction_kind
                != FX_FIX_RESERVATION_CREATE_TRANSACTION_KIND_V1
            {
                return Err((
                    "wrong_transaction_kind",
                    "fx_fix_reservation_create_v1 transaction kind mismatch".to_string(),
                ));
            }
            let state = ledger
                .fx_fix_states
                .iter()
                .find(|state| state.packet.packet_hash == operation.fix_packet_hash)
                .ok_or_else(|| {
                    (
                        "fx_fix_packet_missing",
                        "fx fix packet is not registered".to_string(),
                    )
                })?;
            if state.packet.operator != operation.operator {
                return Err((
                    "fx_fix_operator_mismatch",
                    "fx fix reservation operator does not match packet operator".to_string(),
                ));
            }
            if !state.accepts_height(block_height) {
                return Err((
                    "fx_fix_not_active",
                    "fx fix is paused, expired, not yet active, or fully filled".to_string(),
                ));
            }
            if operation.expires_at_height < block_height
                || operation.expires_at_height > state.packet.expires_at_height
            {
                return Err((
                    "fx_fix_reservation_expiry_invalid",
                    "reservation expiry must include the current height and not exceed the fix expiry"
                        .to_string(),
                ));
            }
            let (expected_quote_atoms, _) = state
                .packet
                .quote_atoms_for_base(operation.base_atoms)
                .map_err(|error| ("fx_fix_reservation_amount_invalid", error))?;
            if operation.quote_atoms != expected_quote_atoms {
                return Err((
                    "fx_fix_reservation_quote_mismatch",
                    format!(
                        "reservation quote_atoms {} does not equal deterministic quote {}",
                        operation.quote_atoms, expected_quote_atoms
                    ),
                ));
            }
            if ledger.fx_fix_reservations.len() >= MAX_FX_FIX_RESERVATIONS {
                return Err((
                    "fx_fix_reservation_limit_reached",
                    format!("fx fix reservation limit {MAX_FX_FIX_RESERVATIONS} reached"),
                ));
            }
            let active_for_fix = ledger
                .fx_fix_reservations
                .iter()
                .filter(|reservation| {
                    reservation.fix_packet_hash == operation.fix_packet_hash
                        && reservation.active_at(block_height)
                })
                .count();
            if active_for_fix >= MAX_ACTIVE_FX_FIX_RESERVATIONS_PER_FIX {
                return Err((
                    "fx_fix_active_reservation_limit_reached",
                    format!(
                        "active reservation limit {MAX_ACTIVE_FX_FIX_RESERVATIONS_PER_FIX} reached for fix"
                    ),
                ));
            }
            if u32::try_from(active_for_fix)
                .ok()
                .and_then(|active| state.fill_count.checked_add(active))
                .is_none_or(|committed| committed >= state.packet.max_fills)
            {
                return Err((
                    "fx_fix_fill_capacity_reserved",
                    "all remaining fix fill slots are already filled or reserved".to_string(),
                ));
            }
            if ledger.fx_fix_reservations.iter().any(|reservation| {
                reservation.action_binding_hash == operation.action_binding_hash
            }) {
                return Err((
                    "duplicate_fx_fix_action_reservation",
                    "action binding hash is already reserved or terminal".to_string(),
                ));
            }
            if ledger.fx_fix_reservations.iter().any(|reservation| {
                reservation.wallet_intent_hash == operation.wallet_intent_hash
            }) {
                return Err((
                    "duplicate_fx_fix_wallet_intent",
                    "wallet intent is already reserved or terminal".to_string(),
                ));
            }
            let (committed_base_atoms, committed_quote_atoms) = ledger
                .fx_fix_reservations
                .iter()
                .filter(|reservation| {
                    reservation.fix_packet_hash == operation.fix_packet_hash
                        && (reservation.active_at(block_height)
                            || reservation.state == FX_FIX_RESERVATION_STATE_FILLED)
                })
                .try_fold((0u128, 0u128), |(base, quote), reservation| {
                    let base = base.checked_add(u128::from(reservation.base_atoms))?;
                    let quote = quote.checked_add(u128::from(reservation.quote_atoms))?;
                    Some((base, quote))
                })
                .ok_or_else(|| {
                    (
                        "fx_fix_reservation_capacity_overflow",
                        "reserved FX fix capacity overflowed u128".to_string(),
                    )
                })?;
            let next_base_atoms = committed_base_atoms
                .checked_add(u128::from(operation.base_atoms))
                .ok_or_else(|| {
                    (
                        "fx_fix_reservation_capacity_overflow",
                        "base FX fix capacity overflowed u128".to_string(),
                    )
                })?;
            let next_quote_atoms = committed_quote_atoms
                .checked_add(u128::from(operation.quote_atoms))
                .ok_or_else(|| {
                    (
                        "fx_fix_reservation_capacity_overflow",
                        "quote FX fix capacity overflowed u128".to_string(),
                    )
                })?;
            if next_base_atoms > u128::from(state.packet.capacity_base_atoms)
                || next_quote_atoms > u128::from(state.packet.capacity_quote_atoms)
            {
                return Err((
                    "fx_fix_capacity_exhausted",
                    "reservation would exceed the fix atom capacity".to_string(),
                ));
            }
            let reservation_id = operation
                .reservation_id()
                .map_err(|error| ("bad_fx_fix_reservation_id", error))?;
            if ledger
                .fx_fix_reservations
                .iter()
                .any(|reservation| reservation.reservation_id == reservation_id)
            {
                return Err((
                    "duplicate_fx_fix_reservation",
                    "fx fix reservation ID already exists".to_string(),
                ));
            }
            let reservation = FxFixReservationV1 {
                reservation_id,
                fix_packet_hash: operation.fix_packet_hash.clone(),
                operator: operation.operator.clone(),
                action_binding_hash: operation.action_binding_hash.clone(),
                base_atoms: operation.base_atoms,
                quote_atoms: operation.quote_atoms,
                wallet_intent_hash: operation.wallet_intent_hash.clone(),
                reservation_nonce: operation.reservation_nonce.clone(),
                created_at_height: block_height,
                expires_at_height: operation.expires_at_height,
                state: FX_FIX_RESERVATION_STATE_ACTIVE.to_string(),
                terminal_at_height: 0,
            };
            reservation
                .validate()
                .map_err(|error| ("bad_fx_fix_reservation", error))?;
            ledger.fx_fix_reservations.push(reservation);
            Ok(())
        }
        AssetTransactionOperation::FxFixReservationReleaseV1(operation) => {
            if transaction.unsigned.transaction_kind
                != FX_FIX_RESERVATION_RELEASE_TRANSACTION_KIND_V1
            {
                return Err((
                    "wrong_transaction_kind",
                    "fx_fix_reservation_release_v1 transaction kind mismatch".to_string(),
                ));
            }
            let reservation = ledger
                .fx_fix_reservations
                .iter_mut()
                .find(|reservation| reservation.reservation_id == operation.reservation_id)
                .ok_or_else(|| {
                    (
                        "fx_fix_reservation_missing",
                        "fx fix reservation does not exist".to_string(),
                    )
                })?;
            if reservation.operator != operation.operator {
                return Err((
                    "fx_fix_operator_mismatch",
                    "fx fix reservation release operator mismatch".to_string(),
                ));
            }
            if reservation.state != FX_FIX_RESERVATION_STATE_ACTIVE {
                return Err((
                    "fx_fix_reservation_terminal",
                    "fx fix reservation is already terminal".to_string(),
                ));
            }
            reservation.state = FX_FIX_RESERVATION_STATE_RELEASED.to_string();
            reservation.terminal_at_height = block_height;
            reservation
                .validate()
                .map_err(|error| ("bad_fx_fix_reservation", error))?;
            Ok(())
        }
        AssetTransactionOperation::NavMintAtNav(operation) => {
            if transaction.unsigned.transaction_kind != NAV_MINT_AT_NAV_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_mint_at_nav transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            ensure_nav_asset_live_for_epoch(
                ledger,
                &nav_asset,
                operation.epoch,
                &operation.reserve_packet_hash,
                block_height,
            )?;
            if nav_asset.issuer != operation.issuer {
                return Err((
                    "nav_issuer_mismatch",
                    "nav_mint_at_nav issuer does not match nav asset issuer".to_string(),
                ));
            }
            if let Some(profile) = nav_profile_for_asset(ledger, &nav_asset) {
                if profile.settle_deadline_blocks > 0 {
                    let overdue = ledger.nav_redemptions.iter().any(|redemption| {
                        redemption.asset_id == operation.asset_id
                            && redemption.state == NAV_REDEMPTION_STATE_PENDING
                            && redemption.created_at_height > 0
                            && block_height
                                > redemption
                                    .created_at_height
                                    .saturating_add(profile.settle_deadline_blocks)
                    });
                    if overdue {
                        return Err((
                            "nav_redemptions_overdue",
                            "nav mint blocked: pending redemptions exceed the profile settlement deadline".to_string(),
                        ));
                    }
                }
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            if compatibility.bridge_verification_rules_active(block_height) {
                ensure_not_vault_bridge_out_of_lane_mint(
                    ledger,
                    &operation.asset_id,
                    "nav_mint_at_nav",
                )?;
            }
            let current_supply = issued_asset_supply(ledger, &operation.asset_id)?;
            let supply_after_mint = current_supply.checked_add(operation.amount).ok_or_else(|| {
                (
                    "issued_supply_overflow",
                    "nav mint would overflow issued supply".to_string(),
                )
            })?;
            if supply_after_mint > nav_asset.circulating_supply {
                return Err((
                    "nav_supply_cap_exceeded",
                    "nav mint would exceed finalized reserve packet supply".to_string(),
                ));
            }
            if let Some(max_supply) = asset.max_supply {
                if supply_after_mint > max_supply {
                    return Err((
                        "issued_supply_cap_exceeded",
                        "nav mint exceeds issued asset max_supply".to_string(),
                    ));
                }
            }
            let gate_active = compatibility.asset_gate_v1_active(block_height);
            if gate_active {
                match asset_gate(
                    ledger,
                    &asset,
                    None,
                    Some(&operation.to),
                    AssetMovementOpKind::NavMint,
                    block_height,
                ) {
                    AssetGateOutcome::Allow => {}
                    AssetGateOutcome::AllowReturnOnly => {
                        return Err((
                            "asset_gate_recipient_ineligible",
                            "nav mint is not a return-only exit".to_string(),
                        ));
                    }
                    AssetGateOutcome::RouteToHold { reason_code } => {
                        return Err((reason_code, "nav mint rejected by asset_gate".to_string()));
                    }
                    AssetGateOutcome::Reject { code, message } => return Err((code, message)),
                }
            }
            let to_index = if gate_active {
                issued_asset_credit_recipient_line_index_gated(
                    ledger,
                    &asset,
                    &operation.to,
                    operation.amount,
                    "nav mint",
                )?
            } else {
                issued_asset_credit_recipient_line_index(
                    ledger,
                    &asset,
                    &operation.to,
                    operation.amount,
                    "nav mint",
                )?
            };
            let (recipient_after, required_limit) = if gate_active {
                prepare_issued_asset_credit_gated(
                    ledger,
                    &asset,
                    &operation.to,
                    to_index,
                    operation.amount,
                    "nav mint",
                )?
            } else {
                prepare_issued_asset_credit(
                    ledger,
                    &asset,
                    &operation.to,
                    to_index,
                    operation.amount,
                    "nav mint",
                )?
            };
            if operation.has_vault_bridge_settlement() {
                apply_nav_mint_vault_bridge_settlement(
                    genesis,
                    ledger,
                    &nav_asset,
                    operation,
                    block_height,
                    compatibility,
                )?;
            }
            apply_prepared_issued_asset_credit(ledger, to_index, recipient_after, required_limit);
            b23_facility_credit_minted_inventory(ledger, operation, block_height, compatibility)?;
            Ok(())
        }
        AssetTransactionOperation::NavRedeemAtNav(operation) => {
            if transaction.unsigned.transaction_kind != NAV_REDEEM_AT_NAV_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_redeem_at_nav transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            ensure_nav_asset_live_for_epoch(
                ledger,
                &nav_asset,
                operation.epoch,
                &operation.reserve_packet_hash,
                block_height,
            )?;
            if nav_asset.issuer != operation.issuer {
                return Err((
                    "nav_issuer_mismatch",
                    "nav_redeem_at_nav issuer does not match nav asset issuer".to_string(),
                ));
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            let nav_unit_scale = 10_u128
                .checked_pow(asset.precision.into())
                .ok_or_else(|| {
                    (
                        "bad_nav_asset_precision",
                        "nav asset precision scale would overflow".to_string(),
                    )
                })?;
            let gate_active = compatibility.asset_gate_v1_active(block_height);
            if gate_active {
                match asset_gate(
                    ledger,
                    &asset,
                    Some(&operation.owner),
                    None,
                    AssetMovementOpKind::NavRedeem,
                    block_height,
                ) {
                    AssetGateOutcome::Allow | AssetGateOutcome::AllowReturnOnly => {}
                    AssetGateOutcome::RouteToHold { reason_code } => {
                        return Err((
                            reason_code,
                            "nav redeem rejected by asset_gate".to_string(),
                        ));
                    }
                    AssetGateOutcome::Reject { code, message } => return Err((code, message)),
                }
            }
            let owner_index =
                trustline_index(ledger, &operation.owner, &operation.asset_id).ok_or_else(
                    || {
                        (
                            "missing_trustline",
                            "nav redeem owner has no trustline for asset".to_string(),
                        )
                    },
                )?;
            if !gate_active {
                ensure_line_can_move(&asset, &ledger.trustlines[owner_index])?;
            }
            if ledger.trustlines[owner_index].balance < operation.amount {
                return Err((
                    "insufficient_issued_balance",
                    "nav redeem amount exceeds owner balance".to_string(),
                ));
            }
            let intent = transaction.account_intent();
            let redemption_id = match &intent {
                Some(origin) => origin.object_id(b"postfiat.nav-redemption.v2"),
                None => nav_redemption_id(&genesis.chain_id, &operation.owner, &operation.asset_id, transaction.unsigned.sequence),
            }
            .map_err(|error| ("bad_nav_redemption", error))?;
            if ledger.nav_redemption(&redemption_id).is_some()
            {
                return Err((
                    "duplicate_nav_redemption",
                    "nav redemption already exists".to_string(),
                ));
            }
            ledger.trustlines[owner_index].balance -= operation.amount;
            let mut redemption = NavRedemption::new_with_unit_scale(
                &genesis.chain_id,
                operation.owner.clone(),
                operation.issuer.clone(),
                operation.asset_id.clone(),
                transaction.unsigned.sequence,
                operation.amount,
                operation.epoch,
                nav_asset.nav_per_unit,
                nav_unit_scale,
                operation.reserve_packet_hash.clone(),
            )
            .map_err(|error| ("bad_nav_redemption", error))?;
            redemption.redemption_id = redemption_id;
            redemption.creation_intent = intent;
            if nav_profile_for_asset(ledger, &nav_asset).is_some() {
                redemption.created_at_height = block_height;
            }
            ledger.nav_redemptions.push(redemption);
            if gate_active {
                auto_prune_empty_implicit_trustline(ledger, &operation.owner, &operation.asset_id)?;
            }
            Ok(())
        }
        AssetTransactionOperation::NavHalt(operation) => {
            if transaction.unsigned.transaction_kind != NAV_HALT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_halt transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger
                .nav_asset_mut(&operation.asset_id)
                .ok_or_else(|| {
                    (
                        "missing_nav_asset",
                        format!("nav asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            if nav_asset.issuer != operation.issuer {
                return Err((
                    "nav_issuer_mismatch",
                    "nav_halt issuer does not match nav asset issuer".to_string(),
                ));
            }
            nav_asset.halted = operation.halted;
            nav_asset.halt_reason = if operation.halted {
                operation.reason.clone()
            } else {
                String::new()
            };
            Ok(())
        }
        AssetTransactionOperation::NavProfileRegister(operation) => {
            if transaction.unsigned.transaction_kind != NAV_PROFILE_REGISTER_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_profile_register transaction kind mismatch".to_string(),
                ));
            }
            let profile = operation
                .to_profile()
                .map_err(|error| ("bad_nav_profile", error))?;
            if ledger.nav_proof_profile(&profile.profile_id).is_some() {
                return Err((
                    "duplicate_nav_profile",
                    "nav proof profile with identical parameters is already registered".to_string(),
                ));
            }
            ledger.nav_proof_profiles.push(profile);
            Ok(())
        }
        AssetTransactionOperation::NavRedeemSettle(operation) => {
            if transaction.unsigned.transaction_kind != NAV_REDEEM_SETTLE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_redeem_settle transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            if nav_asset.issuer != operation.issuer
                && nav_asset.redemption_account != operation.issuer
            {
                return Err((
                    "nav_issuer_mismatch",
                    "nav_redeem_settle issuer must be the nav asset issuer or redemption account".to_string(),
                ));
            }
            let redemption = ledger
                .nav_redemption_mut(&operation.redemption_id)
                .ok_or_else(|| {
                    (
                        "missing_nav_redemption",
                        "nav_redeem_settle references missing redemption".to_string(),
                    )
                })?;
            if redemption.asset_id != operation.asset_id {
                return Err((
                    "nav_redemption_asset_mismatch",
                    "nav_redeem_settle redemption does not belong to asset".to_string(),
                ));
            }
            if redemption.state != NAV_REDEMPTION_STATE_PENDING {
                return Err((
                    "nav_redemption_not_pending",
                    "nav_redeem_settle requires a pending redemption".to_string(),
                ));
            }
            let redemption_snapshot = redemption.clone();
            if operation.has_vault_bridge_settlement() {
                apply_nav_redeem_vault_bridge_settlement(
                    genesis,
                    ledger,
                    &nav_asset,
                    operation,
                    &redemption_snapshot,
                    block_height,
                    compatibility,
                )?;
            }
            let redemption = ledger
                .nav_redemption_mut(&operation.redemption_id)
                .ok_or_else(|| {
                    (
                        "missing_nav_redemption",
                        "nav_redeem_settle references missing redemption".to_string(),
                    )
                })?;
            redemption.state = NAV_REDEMPTION_STATE_SETTLED.to_string();
            redemption.settlement_receipt_hash = operation.settlement_receipt_hash.clone();
            Ok(())
        }
        AssetTransactionOperation::NavAttestorRegister(operation) => {
            if transaction.unsigned.transaction_kind != NAV_ATTESTOR_REGISTER_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_attestor_register transaction kind mismatch".to_string(),
                ));
            }
            if ledger.nav_attestor(&operation.attestor).is_some() {
                return Err((
                    "duplicate_nav_attestor",
                    "attestor address is already registered".to_string(),
                ));
            }
            if operation.bond > 0 {
                let account = ledger.account_mut(&operation.attestor).ok_or_else(|| {
                    (
                        "missing_attestor_account",
                        "nav attestor account does not exist".to_string(),
                    )
                })?;
                let balance_after = account.balance.checked_sub(operation.bond).ok_or_else(|| {
                    (
                        "insufficient_funds",
                        "attestor balance is too low for registration bond".to_string(),
                    )
                })?;
                if let Some(message) =
                    account_reserve_violation(&operation.attestor, balance_after)
                {
                    return Err(("below_account_reserve", message));
                }
                account.balance = balance_after;
            }
            ledger.nav_attestors.push(NavAttestor {
                address: operation.attestor.clone(),
                domain: operation.domain.clone(),
                bond: operation.bond,
                registered_at_height: block_height,
            });
            Ok(())
        }
        AssetTransactionOperation::NavReserveAttest(operation) => {
            if transaction.unsigned.transaction_kind != NAV_RESERVE_ATTEST_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "nav_reserve_attest transaction kind mismatch".to_string(),
                ));
            }
            let nav_asset = ledger.nav_asset(&operation.asset_id).cloned().ok_or_else(|| {
                (
                    "missing_nav_asset",
                    format!("nav asset `{}` does not exist", operation.asset_id),
                )
            })?;
            let profile = nav_profile_for_asset(ledger, &nav_asset).cloned().ok_or_else(|| {
                (
                    "nav_profile_not_attestable",
                    "nav_reserve_attest requires a registered proof profile".to_string(),
                )
            })?;
            if profile.verifier_kind != NAV_PROFILE_VERIFIER_MULTI_FETCH {
                return Err((
                    "nav_profile_not_attestable",
                    "nav_reserve_attest only applies to multi-fetch-quorum profiles".to_string(),
                ));
            }
            if ledger.nav_attestor(&operation.attestor).is_none() {
                return Err((
                    "unregistered_nav_attestor",
                    "nav_reserve_attest requires a registered attestor (nav_attestor_register)".to_string(),
                ));
            }
            let packet = ledger
                .nav_reserve_packet_mut(
                    &operation.asset_id,
                    operation.epoch,
                    &operation.reserve_packet_hash,
                )
                .ok_or_else(|| {
                    (
                        "missing_nav_reserve_packet",
                        "nav_reserve_attest references missing reserve packet".to_string(),
                    )
                })?;
            if packet.state != NAV_RESERVE_STATE_SUBMITTED {
                return Err((
                    "nav_packet_not_submitted",
                    "nav_reserve_attest requires a submitted reserve packet".to_string(),
                ));
            }
            if packet
                .attestations
                .iter()
                .any(|attestation| attestation.attestor == operation.attestor)
            {
                return Err((
                    "duplicate_nav_attestation",
                    "attestor has already attested this reserve packet".to_string(),
                ));
            }
            if packet.attestations.len() >= MAX_NAV_ATTESTATIONS_PER_PACKET {
                return Err((
                    "nav_attestations_full",
                    "reserve packet attestation list is full".to_string(),
                ));
            }
            packet.attestations.push(NavReserveAttestation {
                attestor: operation.attestor.clone(),
                pass: operation.pass,
                observation_root: operation.observation_root.clone(),
                attested_at_height: block_height,
            });
            Ok(())
        }
        AssetTransactionOperation::ArcHeaderSync(op) => apply_arc_header_sync(ledger, op, block_height, compatibility),
        AssetTransactionOperation::ArcDepositCancel(op) => apply_arc_deposit_cancel(ledger, op, block_height,
            compatibility, orchard_balances_for_bridge_claim(compatibility, block_height, orchard_balances)),
        AssetTransactionOperation::VaultBridgeDepositPropose(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_DEPOSIT_PROPOSE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_deposit_propose transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_deposit_propose_with_genesis(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::VaultBridgeDepositChallenge(operation) => {
            if transaction.unsigned.transaction_kind
                != VAULT_BRIDGE_DEPOSIT_CHALLENGE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_deposit_challenge transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_deposit_challenge(ledger, operation, block_height)
        }
        AssetTransactionOperation::VaultBridgeDepositAttest(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_DEPOSIT_ATTEST_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_deposit_attest transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_deposit_attest_with_compatibility(
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::VaultBridgeDepositFinalize(operation) => {
            if transaction.unsigned.transaction_kind
                != VAULT_BRIDGE_DEPOSIT_FINALIZE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_deposit_finalize transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_deposit_finalize_with_compatibility(
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::VaultBridgeDepositClaim(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_DEPOSIT_CLAIM_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_deposit_claim transaction kind mismatch".to_string(),
                ));
            }
            let orchard_balances = orchard_balances_for_bridge_claim(
                compatibility,
                block_height,
                orchard_balances,
            );
            apply_vault_bridge_deposit_claim_with_orchard_and_holds(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
                orchard_balances,
                bridge_hold_events,
            )
        }
        AssetTransactionOperation::VaultBridgeFastIngressLifecycle(operation) => {
            if transaction.unsigned.transaction_kind
                != VAULT_BRIDGE_FAST_INGRESS_LIFECYCLE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_fast_ingress_lifecycle transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_fast_ingress_lifecycle(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::VaultBridgeReceiptSubmit(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_RECEIPT_SUBMIT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_receipt_submit transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_receipt_submit(genesis, ledger, operation, block_height)
        }
        AssetTransactionOperation::VaultBridgeReceiptCount(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_RECEIPT_COUNT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_receipt_count transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_receipt_count(ledger, operation, block_height, nav_gate.is_some())
        }
        AssetTransactionOperation::VaultBridgeMintFromReceipts(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_MINT_FROM_RECEIPTS_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_mint_from_receipts transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_mint_from_receipts(
                genesis,
                ledger,
                transaction,
                operation,
                block_height,
                compatibility,
                bridge_hold_events,
            )
        }
        AssetTransactionOperation::VaultBridgeBurnToRedeem(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_burn_to_redeem transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_burn_to_redeem(
                genesis,
                ledger,
                transaction,
                operation,
                block_height,
                compatibility,
                orchard_balances,
            )
        }
        AssetTransactionOperation::VaultBridgeRedeemSettle(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_REDEEM_SETTLE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_redeem_settle transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_redeem_settle_with_compatibility(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::VaultBridgeBucketImpair(operation) => {
            if transaction.unsigned.transaction_kind != VAULT_BRIDGE_BUCKET_IMPAIR_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_bucket_impair transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_bucket_impair(ledger, operation, block_height, nav_gate.is_some())
        }
        AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(operation) => {
            if transaction.unsigned.transaction_kind
                != VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "vault_bridge_nav_subscription_allocate transaction kind mismatch".to_string(),
                ));
            }
            apply_vault_bridge_nav_subscription_allocate_with_compatibility(
                genesis,
                ledger,
                &transaction.unsigned.source,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::PftlUniswapRouteInit(operation) => {
            if transaction.unsigned.transaction_kind != PFTL_UNISWAP_ROUTE_INIT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_route_init transaction kind mismatch".to_string(),
                ));
            }
            if hardened
                || genesis.inbound_required(block_height)
                || !compatibility.allow_unverified_pftl_uniswap_bridge_replay
            {
                crate::pftl_uniswap_ethereum_verification::verify_live_route_initialization(
                    genesis, ledger, &bridge_rules, block_height, operation,
                )?;
            }
            apply_pftl_uniswap_route_init(genesis, ledger, operation, block_height)
        }
        AssetTransactionOperation::PftlUniswapRouteInitV2(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_ROUTE_INIT_V2_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_route_init_v2 transaction kind mismatch".to_string(),
                ));
            }
            if operation.route_id.starts_with("NATIVE_ONLY-") && require_native_market(genesis, block_height).is_ok() {
                let native = native_initialization(ledger, operation)?;
                apply_pftl_uniswap_route_init_v2(genesis, ledger, &native, block_height)?;
                return pilot_inventory(ledger);
            }
            if hardened
                || genesis.inbound_required(block_height)
                || !compatibility.allow_unverified_pftl_uniswap_bridge_replay
            {
                crate::pftl_uniswap_ethereum_verification::verify_live_route_initialization_v2(
                    genesis, ledger, &bridge_rules, block_height, operation,
                )?;
            }
            apply_pftl_uniswap_route_init_v2(genesis, ledger, operation, block_height)
        }
        AssetTransactionOperation::PftlUniswapPrimarySubscribe(operation) => {
            if transaction.unsigned.transaction_kind != PFTL_UNISWAP_PRIMARY_SUBSCRIBE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_primary_subscribe transaction kind mismatch".to_string(),
                ));
            }
            if !compatibility.allow_unverified_pftl_uniswap_bridge_replay {
                let route = ledger.pftl_uniswap_route(&operation.route_id).ok_or_else(|| {
                    (
                        "missing_pftl_uniswap_route",
                        format!("PFTL-Uniswap route `{}` is missing", operation.route_id),
                    )
                })?;
                crate::pftl_uniswap_ethereum_verification::verify_live_route_reference(
                    genesis, ledger, &bridge_rules, block_height, route,
                )?;
            }
            apply_pftl_uniswap_primary_subscribe(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::PftlUniswapOrderReserve(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_ORDER_RESERVE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_order_reserve transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_order_reserve(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::PftlUniswapOrderRelease(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_ORDER_RELEASE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_order_release transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_order_release(ledger, operation, block_height, compatibility)
        }
        AssetTransactionOperation::PftlUniswapPrimarySubscribeV2(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_PRIMARY_SUBSCRIBE_V2_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_primary_subscribe_v2 transaction kind mismatch".to_string(),
                ));
            }
            let route = ledger.pftl_uniswap_route(&operation.route_id).ok_or_else(|| {
                (
                    "missing_pftl_uniswap_route",
                    format!("PFTL-Uniswap route `{}` is missing", operation.route_id),
                )
            })?;
            if !route.native_only() && !compatibility.allow_unverified_pftl_uniswap_bridge_replay {
                crate::pftl_uniswap_ethereum_verification::verify_live_route_reference(
                    genesis, ledger, &bridge_rules, block_height, route,
                )?;
            }
            apply_pftl_uniswap_primary_subscribe_v2(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::PftlUniswapRedemptionFund(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_REDEMPTION_FUND_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_redemption_fund transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_redemption_fund(
                ledger,
                operation,
                block_height,
                price.map(|_| block_height),
            )
        }
        AssetTransactionOperation::PftlUniswapPrimaryRedeem(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_PRIMARY_REDEEM_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_primary_redeem transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_primary_redeem(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::PftlUniswapRouteEpochAdvance(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_ROUTE_EPOCH_ADVANCE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_route_epoch_advance transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_route_epoch_advance(ledger, operation, block_height)
        }
        AssetTransactionOperation::PftlUniswapRoutePause(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_ROUTE_PAUSE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_route_pause transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_route_pause(ledger, operation, block_height)
        }
        AssetTransactionOperation::PftlUniswapExportDebit(operation) => {
            if transaction.unsigned.transaction_kind != PFTL_UNISWAP_EXPORT_DEBIT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_export_debit transaction kind mismatch".to_string(),
                ));
            }
            if hardened
                || genesis.inbound_required(block_height)
                || !compatibility.allow_unverified_pftl_uniswap_bridge_replay
            {
                let route = ledger
                    .pftl_uniswap_route(&operation.route_id)
                    .ok_or_else(|| {
                        (
                            "missing_pftl_uniswap_route",
                            format!("PFTL-Uniswap route `{}` is missing", operation.route_id),
                        )
                    })?;
                crate::pftl_uniswap_ethereum_verification::verify_live_export(
                    genesis, ledger, &bridge_rules, block_height, route, operation,
                )?;
            }
            apply_pftl_uniswap_export_debit(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
            )
        }
        AssetTransactionOperation::PftlUniswapDestinationConsume(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_DESTINATION_CONSUME_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_destination_consume transaction kind mismatch".to_string(),
                ));
            }
            if hardened
                || genesis.inbound_required(block_height)
                || !compatibility.allow_unverified_pftl_uniswap_bridge_replay
            {
                let route = ledger
                    .pftl_uniswap_route(&operation.route_id)
                    .ok_or_else(|| {
                        (
                            "missing_pftl_uniswap_route",
                            format!("PFTL-Uniswap route `{}` is missing", operation.route_id),
                        )
                    })?;
                let packet = route
                    .export_packets
                    .get(&operation.packet_hash)
                    .ok_or_else(|| {
                        (
                            "unknown_pftl_uniswap_export_packet",
                            "destination consume references unknown export packet".to_string(),
                        )
                    })?;
                if hardened && packet.status != PFTL_UNISWAP_EXPORT_STATUS_SOURCE_DEBITED {
                    return Err(("pftl_uniswap_packet_not_consumable", "packet already settled".into()));
                }
                crate::pftl_uniswap_ethereum_verification::verify_destination_consume(
                    genesis, ledger, &bridge_rules, block_height, route, packet, operation,
                )?;
            }
            apply_pftl_uniswap_destination_consume(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility.allow_legacy_pftl_uniswap_disabled_live_value_replay,
            )
        }
        AssetTransactionOperation::PftlUniswapRefundSource(operation) => {
            if transaction.unsigned.transaction_kind != PFTL_UNISWAP_REFUND_SOURCE_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_refund_source transaction kind mismatch".to_string(),
                ));
            }
            if !hardened && operation.cancellation_heights() != Ok(None) {
                return Err(("pftl_uniswap_cancel_heights_invalid", "refund heights before activation".into()));
            }
            // Historical blocks verified before the local status checks. Hardened
            // execution verifies inside the transition, after those cheap checks.
            if !hardened
                && (genesis.inbound_required(block_height)
                    || !compatibility.allow_unverified_pftl_uniswap_bridge_replay)
            {
                let route = ledger
                    .pftl_uniswap_route(&operation.route_id)
                    .ok_or_else(|| {
                        (
                            "missing_pftl_uniswap_route",
                            format!("PFTL-Uniswap route `{}` is missing", operation.route_id),
                        )
                    })?;
                let packet = route
                    .export_packets
                    .get(&operation.packet_hash)
                    .ok_or_else(|| {
                        (
                            "unknown_pftl_uniswap_export_packet",
                            "refund references unknown export packet".to_string(),
                        )
                    })?;
                crate::pftl_uniswap_ethereum_verification::verify_source_refund(
                    genesis, ledger, &bridge_rules, block_height, route, packet, operation,
                )?;
            }
            apply_pftl_uniswap_refund_source(genesis, ledger, operation, block_height, bridge_rules)
        }
        AssetTransactionOperation::PftlUniswapReturnImport(operation) => {
            if transaction.unsigned.transaction_kind != PFTL_UNISWAP_RETURN_IMPORT_TRANSACTION_KIND {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_return_import transaction kind mismatch".to_string(),
                ));
            }
            if hardened
                || genesis.inbound_required(block_height)
                || !compatibility.allow_unverified_pftl_uniswap_bridge_replay
            {
                let route = ledger
                    .pftl_uniswap_route(&operation.route_id)
                    .ok_or_else(|| {
                        (
                            "missing_pftl_uniswap_route",
                            format!("PFTL-Uniswap route `{}` is missing", operation.route_id),
                        )
                    })?;
                crate::pftl_uniswap_ethereum_verification::verify_return_import(
                    genesis, ledger, &bridge_rules, block_height, route, operation,
                )?;
            }
            apply_pftl_uniswap_return_import(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility,
                bridge_hold_events,
            )
        }
        AssetTransactionOperation::PftlUniswapRouteBridgePolicyUpdate(operation) => {
            if transaction.unsigned.transaction_kind
                != PFTL_UNISWAP_ROUTE_BRIDGE_POLICY_UPDATE_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "pftl_uniswap_route_bridge_policy_update transaction kind mismatch".to_string(),
                ));
            }
            apply_pftl_uniswap_route_bridge_policy_update(genesis, ledger, operation, block_height, &bridge_rules)
        }
        AssetTransactionOperation::ExternalLaneReleaseV1(operation) => {
            if transaction.unsigned.transaction_kind
                != postfiat_types::EXTERNAL_LANE_RELEASE_TRANSACTION_KIND_V1
            {
                return Err((
                    "wrong_transaction_kind",
                    "external_lane_release_v1 transaction kind mismatch".to_string(),
                ));
            }
            crate::external_lane_release::execute_external_lane_release(
                genesis,
                ledger,
                operation,
                block_height,
                compatibility.external_lane_release_caps,
                compatibility.external_lane_committees,
                compatibility.external_lane_governed,
            )
        }
        AssetTransactionOperation::ExternalLaneExportV1(operation) => {
            if transaction.unsigned.transaction_kind
                != postfiat_types::EXTERNAL_LANE_EXPORT_TRANSACTION_KIND_V1
            {
                return Err((
                    "wrong_transaction_kind",
                    "external_lane_export_v1 transaction kind mismatch".to_string(),
                ));
            }
            crate::external_lane_release::apply_external_lane_export_with_caps(
                genesis,
                ledger,
                operation,
                &transaction.unsigned.source,
                asset_transaction_tx_id(transaction),
                block_height,
                compatibility.external_lane_release_caps,
                compatibility.external_lane_governed.caps,
                compatibility.external_lane_export_root_active(block_height),
            )
        }
        AssetTransactionOperation::BridgeHoldClaim(operation) => {
            if transaction.unsigned.transaction_kind
                != postfiat_types::BRIDGE_HOLD_CLAIM_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "bridge_hold_claim transaction kind mismatch".to_string(),
                ));
            }
            if !compatibility.asset_gate_v1_active(block_height) {
                return Err((
                    "asset_gate_not_active",
                    format!("bridge_hold_claim is not active at block height {block_height}"),
                ));
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            let hold_key =
                postfiat_types::asset_bridge_hold_key(&operation.asset_id, &operation.recipient);
            let hold_amount = ledger
                .asset_bridge_holds
                .get(&hold_key)
                .ok_or_else(|| {
                    (
                        "missing_bridge_hold",
                        format!(
                            "no bridge hold exists for asset `{}` and recipient `{}`",
                            operation.asset_id, operation.recipient
                        ),
                    )
                })?
                .amount;
            if operation.amount > hold_amount {
                return Err((
                    "insufficient_bridge_hold_balance",
                    "bridge_hold_claim amount exceeds held balance".to_string(),
                ));
            }
            match asset_gate(
                ledger,
                &asset,
                None,
                Some(&operation.recipient),
                AssetMovementOpKind::BridgeHoldClaim,
                block_height,
            ) {
                AssetGateOutcome::Allow => {}
                AssetGateOutcome::AllowReturnOnly => {
                    return Err((
                        "asset_gate_recipient_ineligible",
                        "bridge_hold_claim requires normal holder eligibility".to_string(),
                    ));
                }
                AssetGateOutcome::RouteToHold { reason_code } => {
                    return Err((
                        reason_code,
                        "bridge_hold_claim rejected by asset_gate".to_string(),
                    ));
                }
                AssetGateOutcome::Reject { code, message } => return Err((code, message)),
            }
            let to_index = issued_asset_credit_recipient_line_index_gated(
                ledger,
                &asset,
                &operation.recipient,
                operation.amount,
                "bridge_hold_claim",
            )?;
            let (recipient_after, required_limit) = prepare_issued_asset_credit_gated(
                ledger,
                &asset,
                &operation.recipient,
                to_index,
                operation.amount,
                "bridge_hold_claim",
            )?;
            apply_prepared_issued_asset_credit(ledger, to_index, recipient_after, required_limit);
            let hold = ledger
                .asset_bridge_holds
                .get_mut(&hold_key)
                .expect("bridge hold verified above");
            hold.amount -= operation.amount;
            hold.last_updated_height = block_height;
            if hold.amount == 0 {
                ledger.asset_bridge_holds.remove(&hold_key);
            }
            bridge_hold_events.push(postfiat_types::AssetBridgeHoldReceiptEventV1 {
                hold_key,
                asset_id: operation.asset_id.clone(),
                recipient: operation.recipient.clone(),
                amount: operation.amount,
                source_reference: asset_transaction_tx_id(transaction),
                reason_code: "bridge_hold_claimed".to_string(),
            });
            Ok(())
        }
        AssetTransactionOperation::BridgeHoldReturn(operation) => {
            if transaction.unsigned.transaction_kind
                != postfiat_types::BRIDGE_HOLD_RETURN_TRANSACTION_KIND
            {
                return Err((
                    "wrong_transaction_kind",
                    "bridge_hold_return transaction kind mismatch".to_string(),
                ));
            }
            if !compatibility.asset_gate_v1_active(block_height) {
                return Err((
                    "asset_gate_not_active",
                    format!("bridge_hold_return is not active at block height {block_height}"),
                ));
            }
            let asset = ledger
                .asset_definition(&operation.asset_id)
                .cloned()
                .ok_or_else(|| {
                    (
                        "missing_asset",
                        format!("asset `{}` does not exist", operation.asset_id),
                    )
                })?;
            let hold_key =
                postfiat_types::asset_bridge_hold_key(&operation.asset_id, &operation.recipient);
            let hold_amount = ledger
                .asset_bridge_holds
                .get(&hold_key)
                .ok_or_else(|| {
                    (
                        "missing_bridge_hold",
                        format!(
                            "no bridge hold exists for asset `{}` and recipient `{}`",
                            operation.asset_id, operation.recipient
                        ),
                    )
                })?
                .amount;
            if operation.amount > hold_amount {
                return Err((
                    "insufficient_bridge_hold_balance",
                    "bridge_hold_return amount exceeds held balance".to_string(),
                ));
            }
            match asset_gate(
                ledger,
                &asset,
                Some(&operation.recipient),
                if operation.burn {
                    None
                } else {
                    Some(asset.issuer.as_str())
                },
                AssetMovementOpKind::BridgeHoldReturnOrBurn,
                block_height,
            ) {
                AssetGateOutcome::Allow | AssetGateOutcome::AllowReturnOnly => {}
                AssetGateOutcome::RouteToHold { reason_code } => {
                    return Err((
                        reason_code,
                        "bridge_hold_return rejected by asset_gate".to_string(),
                    ));
                }
                AssetGateOutcome::Reject { code, message } => return Err((code, message)),
            }
            let hold = ledger
                .asset_bridge_holds
                .get_mut(&hold_key)
                .expect("bridge hold verified above");
            hold.amount -= operation.amount;
            hold.last_updated_height = block_height;
            if hold.amount == 0 {
                ledger.asset_bridge_holds.remove(&hold_key);
            }
            bridge_hold_events.push(postfiat_types::AssetBridgeHoldReceiptEventV1 {
                hold_key,
                asset_id: operation.asset_id.clone(),
                recipient: operation.recipient.clone(),
                amount: operation.amount,
                source_reference: asset_transaction_tx_id(transaction),
                reason_code: if operation.burn {
                    "bridge_hold_burned".to_string()
                } else {
                    "bridge_hold_returned".to_string()
                },
            });
            Ok(())
        }
    }?;
    if nav_gate.is_some() {
        nav_overlay::account(prior, ledger, op, block_height, price, orchard_balances)?;
    }
    pilot_inventory(ledger)
}

fn orchard_balances_for_bridge_claim(
    compatibility: AssetExecutionCompatibility,
    block_height: u64,
    orchard_balances: &[AssetOrchardAssetBalance],
) -> &[AssetOrchardAssetBalance] {
    if compatibility.orchard_aware_bridge_claim_active(block_height) {
        orchard_balances
    } else {
        &[]
    }
}
