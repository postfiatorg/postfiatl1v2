use super::*;
use postfiat_types::{
    SolanaDepositPublicValues, SolanaProofOperation, SolanaRouteState, SOLANA_DEPOSIT_PROOF,
};

type Rejection = (&'static str, String);

/// The archived local proof fixtures execute at heights 10–13. Existing
/// networks use a separate release boundary. Always check the executing
/// block, never a backdated activation_height from a proposed profile.
fn requires_safety(chain: &str, height: u64) -> bool {
    match chain {
        "postfiat-wan-devnet-2" | "postfiat-testnet-1" => height >= 4096,
        "postfiat-local" | "" => height >= 32,
        _ => true,
    }
}

/// Run once on the signed governance transition, not on every profile hash.
pub fn verify_solana_anchor(
    pins: &postfiat_types::SolanaRoutePins,
    chain: &str,
    height: u64,
) -> Result<(), String> {
    use pfusdc_sol_ingress_program::{
        certificate::{valid_pubkey, verify_possessions, Validator, ValidatorSet},
        handoff::known_key_table_hash,
    };
    let Some(policy) = &pins.safety else {
        return if requires_safety(chain, height) {
            // Live postfiat-testnet-1 block 6506 persisted this. Keep byte-identical for replay.
            Err("missing governed Solana limits and BLS proofs of possession".into())
        } else {
            Ok(())
        };
    };
    policy.validate()?;
    pins.anchor.validate()?;
    let explicit_pop = !policy.ranked_pop_hex.is_empty();
    let (rows, width) = if explicit_pop {
        (&policy.ranked_pop_hex, 152)
    } else {
        // Governance authenticates the Mainnet VoteStateV4 snapshot. The
        // Vote program checks possession at registration and stores only the key.
        if pins.genesis_hash != postfiat_types::SOLANA_MAINNET_GENESIS_HASH {
            return Err("Solana ranked keys require Mainnet genesis or explicit PoPs".into());
        }
        (&policy.ranked_keys_hex, 56)
    };
    let bytes = hex_to_bytes(rows).map_err(|_| "invalid Solana ranked rows")?;
    let mut validators = Vec::new();
    let mut proofs = Vec::new();
    for row in bytes.chunks_exact(width) {
        let pubkey = row[..48].try_into().unwrap();
        if !explicit_pop && !valid_pubkey(&pubkey) {
            return Err("invalid Solana BLS public key".into());
        }
        validators.push(Validator {
            pubkey,
            stake: u64::from_le_bytes(row[48..56].try_into().unwrap()),
        });
        proofs.extend_from_slice(&row[56..]);
    }
    let total = pins
        .anchor
        .total_stake
        .parse()
        .map_err(|_| "invalid Solana stake")?;
    let set =
        ValidatorSet::new(validators, total).map_err(|e| format!("invalid Solana ranks: {e:?}"))?;
    // ValidatorSet also supports partial handoff lists. A keys-only anchor
    // must account for the entire governed denominator.
    if !explicit_pop
        && set
            .validators
            .iter()
            .map(|v| u128::from(v.stake))
            .sum::<u128>()
            != total
    {
        return Err("Solana ranked keys do not cover total stake".into());
    }
    let mut keys: Vec<_> = set.validators.iter().map(|v| v.pubkey).collect();
    keys.sort_unstable();
    let table = known_key_table_hash(&keys).map_err(|_| "invalid Solana key table")?;
    if bytes_to_hex(&set.hash()) != pins.anchor.validator_set_hash
        || bytes_to_hex(&table) != pins.anchor.known_key_table_hash
    {
        return Err("Solana ranked witness does not open both governed commitments".into());
    }
    if explicit_pop {
        verify_possessions(set.validators.iter().map(|v| &v.pubkey), &proofs)
            .map_err(|_| "invalid Solana proof of possession")?;
    }
    Ok(())
}

fn check_mint_limits(
    ledger: &LedgerState,
    profile: &postfiat_types::VaultBridgeRouteProfileV1,
    policy: &postfiat_types::SolanaIngressSafety,
    height: u64,
    values: &SolanaDepositPublicValues,
) -> Result<(), Rejection> {
    // Gross credits (including holds), never net of burns. Source domain is
    // stable across key, bucket, and anchor rotations. Include this whole
    // batch before mutating any trustline or backing record.
    let domain = profile.source_domain();
    let overflow = || ("solana_mint_overflow", "Solana issuance overflow".into());
    let mut cumulative = values.receipts.iter().try_fold(0u64, |sum, r| {
        sum.checked_add(r.amount_atoms).ok_or_else(overflow)
    })?;
    let mut rolling = cumulative;
    for r in ledger
        .vault_bridge_receipts
        .iter()
        .filter(|r| r.solana_deposit_evidence.is_some() && r.source_domain == domain)
    {
        cumulative = cumulative
            .checked_add(r.amount_atoms)
            .ok_or_else(overflow)?;
        let age = height
            .checked_sub(r.created_at_height)
            .ok_or_else(overflow)?;
        if age < policy.window_blocks {
            rolling = rolling.checked_add(r.amount_atoms).ok_or_else(overflow)?;
        }
    }
    if cumulative > policy.cumulative_atoms {
        return Err((
            "solana_mint_cap",
            "Solana cumulative mint cap exceeded".into(),
        ));
    }
    if rolling > policy.rolling_atoms {
        return Err((
            "solana_mint_rate",
            "Solana rolling mint cap exceeded".into(),
        ));
    }
    Ok(())
}

fn exclude_expired(
    ledger: &mut LedgerState,
    operation: &SolanaProofOperation,
    route: &SolanaRouteState,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    secondary: bool,
) -> Result<(), Rejection> {
    let profile = &route.profile;
    let pins = profile
        .solana
        .as_ref()
        .ok_or(("invalid_solana_route", "missing pins".into()))?;
    if pins.safety.is_none()
        || height < profile.activation_height
        || compatibility
            .bridge_exit_root_activation_height
            .is_none_or(|h| h == 0 || h > height)
        || profile
            .profile_hash()
            .map_err(|e| ("invalid_solana_route", e))?
            != operation.profile_hash
    {
        return Err((
            "solana_exclusion_disabled",
            "requires a governed safety profile and exit root".into(),
        ));
    }
    // Permissionless even after supersession or route expiry. A preimage
    // cannot release funds or prove existence. It can only retire this ID.
    let leaf = postfiat_types::SolanaDepositExclusion::from_receipt(
        &profile.vault_address,
        &pins.route_binding,
        &operation.public_values,
        &operation.proof,
        height,
    )
    .map_err(|e| ("invalid_solana_exclusion", e))?;
    if ledger
        .solana_clients()
        .any(|r| r.exclusions.contains_key(&leaf.deposit_id))
        || ledger.vault_bridge_receipts.iter().any(|r| {
            r.solana_deposit_evidence
                .as_ref()
                .is_some_and(|e| e.deposit_id == leaf.deposit_id)
        })
    {
        return Err((
            "solana_deposit_consumed",
            "deposit already credited or excluded".into(),
        ));
    }
    let client = if secondary {
        ledger
            .additional_solana_routes
            .get_mut(&operation.profile_hash)
    } else {
        ledger.solana_route.as_mut()
    }
    .expect("route loaded above");
    client.exclusions.insert(leaf.deposit_id.clone(), leaf);
    Ok(())
}

pub(super) fn apply_proof(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    operation: &SolanaProofOperation,
    height: u64,
    compatibility: AssetExecutionCompatibility,
    orchard_balances: &[AssetOrchardAssetBalance],
    bridge_hold_events: &mut Vec<postfiat_types::AssetBridgeHoldReceiptEventV1>,
) -> Result<(), Rejection> {
    let secondary = ledger
        .additional_solana_routes
        .contains_key(&operation.profile_hash);
    let route = ledger
        .additional_solana_routes
        .get(&operation.profile_hash)
        .or(ledger.solana_route.as_ref())
        .cloned()
        .ok_or((
            "solana_bridge_disabled",
            "Solana route has no activation".into(),
        ))?;
    let profile = &route.profile;
    if operation.proof_kind == postfiat_types::SOLANA_EXCLUSION_PROOF {
        return exclude_expired(ledger, operation, &route, height, compatibility, secondary);
    }
    if ledger.solana_route_superseded(profile) {
        return Err((
            "solana_route_superseded",
            "Solana route revision has been retired".into(),
        ));
    }
    if !(profile.activation_height..profile.expires_at_height).contains(&height) {
        return Err((
            "solana_bridge_disabled",
            "Solana proof outside active heights".into(),
        ));
    }
    let hash = profile
        .profile_hash()
        .map_err(|e| ("invalid_solana_route", e))?;
    if operation.profile_hash != hash {
        return Err((
            "solana_route_mismatch",
            "Solana proof targets another profile".into(),
        ));
    }
    let pins = profile
        .solana
        .as_ref()
        .ok_or(("invalid_solana_route", "missing Solana pins".into()))?;
    if pins.safety.is_none() && requires_safety(&genesis.chain_id, height) {
        return Err((
            "solana_safety_required",
            "Solana route needs a PoP-verified anchor".into(),
        ));
    }
    let (verifier_kind, vkey) = match operation.proof_kind.as_str() {
        SOLANA_DEPOSIT_PROOF => (
            profile.verifier_kind.as_str(),
            &profile.verifier_program_vkey,
        ),
        postfiat_types::SOLANA_HANDOFF_PROOF => (
            postfiat_types::SOLANA_HANDOFF_PROOF,
            &pins.handoff_program_vkey,
        ),
        _ => {
            return Err((
                "invalid_solana_proof_kind",
                "Unsupported Solana proof".into(),
            ))
        }
    };
    verify_bounded_sp1_groth16_with_config(
        verifier_kind,
        &operation.proof_kind,
        vkey,
        profile.max_proof_bytes,
        profile.max_public_values_bytes,
        &operation.proof,
        &operation.public_values,
    )
    .map_err(|error| (error.code(), error.message()))?;
    if operation.proof_kind == postfiat_types::SOLANA_HANDOFF_PROOF {
        let client = if secondary {
            ledger
                .additional_solana_routes
                .get_mut(&operation.profile_hash)
        } else {
            ledger.solana_route.as_mut()
        };
        let enforce_bounds = compatibility.solana_epoch_history_bounds_v1_active(genesis, height);
        client
            .expect("route loaded above")
            .apply_verified_handoff_with_bounds(&operation.public_values, enforce_bounds)
            .map_err(|e| ("invalid_solana_handoff", e))?;
        return Ok(());
    }
    credit_verified(
        genesis,
        ledger,
        &route,
        &hash,
        &operation.public_values,
        height,
        compatibility,
        orchard_balances,
        bridge_hold_events,
    )
}

// Entry through apply_asset_operation runs on the transaction's scratch ledger.
// Any failure in a later receipt rolls back the entire batch, including fees.
#[allow(clippy::too_many_arguments)]
fn credit_verified(
    genesis: &Genesis,
    ledger: &mut LedgerState,
    route: &SolanaRouteState,
    hash: &str,
    public_values: &[u8],
    height: u64,
    compatibility: AssetExecutionCompatibility,
    orchard_balances: &[AssetOrchardAssetBalance],
    bridge_hold_events: &mut Vec<postfiat_types::AssetBridgeHoldReceiptEventV1>,
) -> Result<(), Rejection> {
    let profile = &route.profile;
    let pins = profile
        .solana
        .as_ref()
        .ok_or(("invalid_solana_route", "missing Solana pins".into()))?;
    let values = SolanaDepositPublicValues::decode(public_values)
        .map_err(|e| ("invalid_solana_deposit_values", e))?;
    if genesis.root_account_hash.is_some() && !values.root_recipient_format {
        return Err((
            "invalid_solana_deposit_values",
            "Solana deposit proof on a root-account genesis requires v3 root-recipient journal magic"
                .into(),
        ));
    }
    if genesis.root_account_hash.is_none() && values.root_recipient_format {
        return Err((
            "invalid_solana_deposit_values",
            "Solana v3 root-recipient journal magic requires a root-account genesis".into(),
        ));
    }
    let certificate_epoch = pins.slot_epoch(values.certificate_slot).ok_or((
        "solana_source_mismatch",
        "invalid Solana certificate epoch".into(),
    ))?;
    if compatibility.solana_epoch_history_bounds_v1_active(genesis, height)
        && certificate_epoch
            < route
                .client
                .epoch
                .saturating_sub(postfiat_types::MAX_EPOCH_LAG)
    {
        return Err((
            "solana_certificate_epoch_stale",
            "Solana deposit certificate epoch exceeds MAX_EPOCH_LAG".into(),
        ));
    }
    let signing_client = route.client_at(certificate_epoch).ok_or((
        "solana_source_mismatch",
        "certificate epoch has no authenticated client".into(),
    ))?;
    if values.validator_set_hash != signing_client.validator_set_hash
        || values.total_stake.to_string() != signing_client.total_stake
    {
        return Err((
            "solana_validator_set_mismatch",
            "Solana proof stake or validator set differs from the current client".into(),
        ));
    }
    let binding = postfiat_types::solana_deposit_route_binding(
        &genesis.chain_id,
        &genesis_hash(genesis),
        &profile.route_id,
        &pins.genesis_hash,
        &profile.vault_address,
    )
    .map_err(|e| ("invalid_solana_route", e))?;
    if values.route_binding != pins.route_binding
        || binding != pins.route_binding
        || values.shred_version != pins.shred_version
    {
        return Err((
            "solana_route_mismatch",
            "Solana route binding or shred version mismatch".into(),
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for evidence in &values.receipts {
        if genesis.root_account_hash.is_some()
            && !postfiat_types::root_accounts::RootAddress::is_canonical(&evidence.recipient)
        {
            return Err((
                "invalid_recipient_address",
                "Solana receipt requires a root account recipient".into(),
            ));
        }
        if evidence.program_id != profile.vault_address
            || evidence.slot < pins.anchor_slot
            || pins
                .slot_epoch(evidence.slot)
                .is_none_or(|e| e < certificate_epoch.saturating_sub(1))
        {
            return Err((
                "solana_source_mismatch",
                "Solana vault or slot outside current anchor".into(),
            ));
        }
        if !ids.insert(&evidence.deposit_id) {
            return Err((
                "duplicate_solana_deposit",
                "duplicate Solana deposit ID".into(),
            ));
        }
    }
    if ledger
        .vault_bridge_receipts
        .iter()
        .filter_map(|r| r.solana_deposit_evidence.as_ref())
        .any(|e| ids.contains(&e.deposit_id))
    {
        return Err((
            "duplicate_solana_deposit",
            "Solana deposit already credited".into(),
        ));
    }
    if ledger
        .solana_clients()
        .any(|r| ids.iter().any(|id| r.exclusions.contains_key(*id)))
    {
        return Err((
            "solana_deposit_excluded",
            "Solana deposit permanently excluded".into(),
        ));
    }
    if let Some(policy) = &pins.safety {
        for receipt in &values.receipts {
            let nonce = hex_to_bytes(&receipt.nonce)
                .map_err(|_| ("invalid_solana_nonce", "invalid nonce".into()))?;
            if postfiat_types::solana_ingress_expiry(&nonce).is_some_and(|expiry| height >= expiry)
            {
                return Err((
                    "solana_deposit_expired",
                    "Solana ingress deadline passed".into(),
                ));
            }
        }
        check_mint_limits(ledger, profile, policy, height, &values)?;
    }
    let family = ledger
        .asset_definition(&profile.asset_id)
        .cloned()
        .ok_or(("missing_asset", "Solana asset family missing".into()))?;
    let bucket = vault_bridge_bucket_id(&family.asset_id, &profile.source_domain(), hash)
        .map_err(|e| ("invalid_solana_route", e))?;
    let series_id =
        postfiat_types::solana_source_series_id(&genesis.chain_id, &family.asset_id, &bucket);
    for evidence in values.receipts {
        let amount = evidence.amount_atoms;
        let recipient = evidence.recipient.clone();
        let receipt = VaultBridgeReceipt::from_solana(&genesis.chain_id, profile, evidence, height)
            .map_err(|e| ("bad_vault_bridge_receipt", e))?;
        let evidence_root = receipt.receipt_id.clone();
        let supply =
            bridge_supply_after_claim(ledger, &family, amount, orchard_balances, compatibility)?;
        let nav = ledger.nav_asset(&family.asset_id).ok_or((
            "missing_nav_asset",
            "Solana asset family has no NAV state".into(),
        ))?;
        let cap = nav.circulating_supply;
        let checkpoint = if supply > cap {
            if supply - cap > amount {
                return Err((
                    "proof_bounded_nav_cap_exceeded",
                    "cap growth exceeds proven Solana backing".into(),
                ));
            }
            Some(
                proof_bounded_nav_cap_checkpoint_hash(
                    &family.asset_id,
                    &profile.route_id,
                    &evidence_root,
                    cap,
                    supply,
                )
                .map_err(|e| ("bad_proof_bounded_nav_checkpoint", e))?,
            )
        } else {
            None
        };
        if recipient == nav.issuer {
            return Err((
                "unsupported_issuer_mint",
                "Solana deposit requires a holder trustline account".into(),
            ));
        }
        let (series, create_series) = bridge_source_series_asset(
            ledger,
            &family,
            &series_id,
            &bucket,
            format!("{} · Solana", family.code),
        )?;
        let settlement = if compatibility.asset_gate_v1_active(height) {
            match asset_gate(
                ledger,
                &series,
                None,
                Some(&recipient),
                AssetMovementOpKind::BridgeCredit,
                height,
            ) {
                AssetGateOutcome::Allow => {
                    let index = issued_asset_credit_recipient_line_index_gated(
                        ledger,
                        &series,
                        &recipient,
                        amount,
                        "Solana deposit",
                    )?;
                    let (balance, limit) = prepare_issued_asset_credit_gated(
                        ledger,
                        &series,
                        &recipient,
                        index,
                        amount,
                        "Solana deposit",
                    )?;
                    BridgeCreditSettlement::Trustline {
                        recipient_index: index,
                        recipient_after: balance,
                        recipient_required: limit,
                    }
                }
                AssetGateOutcome::RouteToHold { reason_code } => {
                    BridgeCreditSettlement::Hold(Box::new(BridgeCreditHold {
                        asset: series.clone(),
                        recipient: recipient.clone(),
                        source_reference: receipt.source_tx_or_attestation.clone(),
                        reason_code,
                    }))
                }
                AssetGateOutcome::AllowReturnOnly => {
                    return Err((
                        "asset_gate_recipient_ineligible",
                        "Solana deposit is not a return-only exit".into(),
                    ));
                }
                AssetGateOutcome::Reject { code, message } => return Err((code, message)),
            }
        } else {
            let index = issued_asset_credit_recipient_line_index(
                ledger,
                &series,
                &recipient,
                amount,
                "Solana deposit",
            )?;
            let (balance, limit) = prepare_issued_asset_credit(
                ledger,
                &series,
                &recipient,
                index,
                amount,
                "Solana deposit",
            )?;
            BridgeCreditSettlement::Trustline {
                recipient_index: index,
                recipient_after: balance,
                recipient_required: limit,
            }
        };
        if let Some(event) = commit_bridge_receipt_credit_settled(
            genesis,
            ledger,
            receipt,
            &evidence_root,
            &family.asset_id,
            height,
            true,
            false,
            create_series,
            settlement,
        )? {
            bridge_hold_events.push(event);
        }
        update_bridge_cap(ledger, &family.asset_id, supply, height, checkpoint)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    mod lean_trace;
    use super::*;
    use postfiat_types::{
        Account, SolanaLightClient, SolanaRoutePins, VaultBridgeRouteProfileV1, SOLANA_USDC_ROUTE,
    };

    fn limits() -> postfiat_types::SolanaIngressSafety {
        postfiat_types::SolanaIngressSafety {
            // Synthetic post-admission state. Governance vectors live in node tests.
            ranked_pop_hex: "01".repeat(152),
            ranked_keys_hex: String::new(),
            cumulative_atoms: 10_000_000,
            rolling_atoms: 5_000_000,
            window_blocks: 3,
        }
    }

    fn install_pop_anchor(pins: &mut SolanaRoutePins) {
        // Independent py_ecc vectors for scalars 1 and 2, as in node's governance test.
        pins.anchor.total_stake = "100".into();
        pins.anchor.validator_set_hash =
            "039cb52b2242250d518dda5c5a538af2fabcd923cd2831b86283a1e4d548648f".into();
        pins.anchor.known_key_table_hash =
            "e913ff3506038867e327cf76a160d3bd16c385c68bfe1111a06d8080144da518".into();
        let witness = concat!(
                "97f1d3a73197d7942695638c4fa9ac0fc3688c4f9774b905a14e3a3f171bac586c55e83ff97a1aeffb3af00adb22c6bb4600000000000000abd367bf7fe788f30632c5d7e92a9958da6164eea2f0cc2d4678a1bcc281f1bede7fc92f5624c84718da7c203f8f69cc016b555c691666c80d48dbebdbb5985eff6618683e563660d926ab2e336376e011717f4d35754ba8cac2b33e0ab21f9a",
                "a572cbea904d67468808c8eb50a9450c9721db309128012543902d0ac358a62ae28f75bb8f1c7c42c39a8c5529bf0f4e1e00000000000000b9c8f3b4acd39eb4a9d1f9bf736202f76db8a1daccd74222b5ca83101fe6fa48c064c81279f3d068ab4cb087a20c317606a9354a75b0960210336f89eca4f7ee2595d5d77ba62d849c55f17fbdce7730766c4d252e5554eb50478ea41e08896e",
        );
        pins.safety = Some(postfiat_types::SolanaIngressSafety {
            ranked_pop_hex: witness.into(),
            ..limits()
        });
    }

    fn mainnet_anchor() -> SolanaRoutePins {
        let mut pins = setup().2.profile.solana.unwrap();
        install_pop_anchor(&mut pins);
        pins.genesis_hash = postfiat_types::SOLANA_MAINNET_GENESIS_HASH.into();
        let policy = pins.safety.as_mut().unwrap();
        let pop = std::mem::take(&mut policy.ranked_pop_hex);
        policy.ranked_keys_hex = format!("{}{}", &pop[..112], &pop[304..416]);
        pins
    }

    #[test]
    fn ranked_witness_encoding_is_exclusive_lowercase_and_bounded() {
        for (explicit, width) in [(true, 304), (false, 112)] {
            let mut policy = limits();
            policy.ranked_pop_hex.clear();
            for (data, valid) in [
                (String::new(), false),
                ("a".repeat(width - 1), false),
                ("F".repeat(width), false),
                ("z".repeat(width), false),
                ("a".repeat(width), true),
                ("a".repeat(2000 * width), true),
                ("a".repeat(2001 * width), false),
            ] {
                if explicit {
                    policy.ranked_pop_hex = data;
                } else {
                    policy.ranked_keys_hex = data;
                }
                assert_eq!(policy.validate().is_ok(), valid);
            }
        }
    }

    #[test]
    fn mainnet_ranked_keys_require_valid_ranks_and_governed_caps() {
        let pins = mainnet_anchor();
        let check = |p: &SolanaRoutePins| verify_solana_anchor(p, "postfiat-testnet-1", 4096);
        check(&pins).unwrap();
        verify_solana_anchor(&pins, "new-chain", 1).unwrap();
        let mut missing = pins.clone();
        missing.safety = None;
        assert!(check(&missing).is_err());
        assert_eq!(
            verify_solana_anchor(&missing, "postfiat-testnet-1", 6506).unwrap_err(),
            "missing governed Solana limits and BLS proofs of possession"
        );
        assert!(verify_solana_anchor(&missing, "new-chain", 1).is_err());

        let rows = &pins.safety.as_ref().unwrap().ranked_keys_hex;
        for (fault, error) in [
            ("identity", "invalid Solana BLS public key"),
            ("non-subgroup", "invalid Solana BLS public key"),
            ("malformed", "invalid Solana BLS public key"),
            ("duplicate", "DuplicatePublicKey"),
            ("rank", "NonCanonicalRank"),
            ("zero", "ZeroStake"),
            ("total", "StakeOverflow"),
            ("set", "both governed commitments"),
            ("table", "both governed commitments"),
            ("network", "Mainnet genesis"),
            ("both", "conflicting"),
            ("neither", "missing"),
            ("cap", "issuance bounds"),
            ("rolling", "issuance bounds"),
            ("window", "issuance bounds"),
        ] {
            let mut candidate = pins.clone();
            let policy = candidate.safety.as_mut().unwrap();
            let data = &mut policy.ranked_keys_hex;
            match fault {
                "identity" => data.replace_range(112..208, &format!("c0{}", "00".repeat(47))),
                // x = 0 gives a point of order three on y² = x³ + 4.
                "non-subgroup" => data.replace_range(112..208, &format!("80{}", "00".repeat(47))),
                "malformed" => data.replace_range(112..208, &"ff".repeat(48)),
                "duplicate" => data.replace_range(112..208, &rows[..96]),
                "rank" => *data = format!("{}{}", &rows[112..], &rows[..112]),
                "zero" => data.replace_range(208.., &"00".repeat(8)),
                "total" => candidate.anchor.total_stake = "99".into(),
                "set" => candidate.anchor.validator_set_hash = "ff".repeat(32),
                "table" => candidate.anchor.known_key_table_hash = "ff".repeat(32),
                "network" => candidate.genesis_hash = "01".repeat(32),
                "both" => policy.ranked_pop_hex = limits().ranked_pop_hex,
                "neither" => data.clear(),
                "cap" => policy.cumulative_atoms = 500_000_001,
                "rolling" => policy.rolling_atoms = policy.cumulative_atoms + 1,
                "window" => policy.window_blocks = 0,
                _ => unreachable!(),
            }
            let reason = check(&candidate).unwrap_err();
            assert!(reason.contains(error), "{fault}: {reason}");
        }
    }

    #[test]
    fn mainnet_explicit_possession_never_falls_back_to_registration() {
        let mut pins = mainnet_anchor();
        install_pop_anchor(&mut pins);
        verify_solana_anchor(&pins, "postfiat-testnet-1", 6506).unwrap();
        let pop = &mut pins.safety.as_mut().unwrap().ranked_pop_hex;
        pop.replace_range(416.., &"00".repeat(96));
        assert_eq!(
            verify_solana_anchor(&pins, "postfiat-testnet-1", 6506).unwrap_err(),
            "invalid Solana proof of possession"
        );
    }

    #[test]
    fn solana_caps_span_revisions_and_include_the_entire_pending_batch() {
        let (genesis, mut ledger, mut route, mut values) = setup();
        route.profile.solana.as_mut().unwrap().safety = Some(limits());
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        let submit = |state: &mut LedgerState, r: &SolanaRouteState, journal: &[u8], h| {
            credit_verified(
                &genesis,
                state,
                r,
                &r.profile.profile_hash().unwrap(),
                journal,
                h,
                AssetExecutionCompatibility::strict(),
                &[],
                &mut Vec::new(),
            )
        };
        let mut batch = values.clone();
        batch.extend_from_within(235..);
        batch[227..231].copy_from_slice(&2u32.to_le_bytes());
        batch[231..235].copy_from_slice(&2u32.to_le_bytes());
        batch[235 + 156] ^= 1;
        let before = ledger.clone();
        assert_eq!(
            submit(&mut ledger, &route, &batch, 10).unwrap_err().0,
            "solana_mint_rate"
        );
        batch[319..327].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            submit(&mut ledger, &route, &batch, 10).unwrap_err().0,
            "solana_mint_overflow"
        );
        assert_eq!(ledger, before);
        submit(&mut ledger, &route, &values, 10).unwrap();
        route.profile.route_epoch += 1;
        route.profile.activation_height = 11;
        ledger
            .additional_solana_routes
            .insert(route.profile.profile_hash().unwrap(), route.clone());
        values[235] += 1;
        assert_eq!(
            submit(&mut ledger, &route, &values, 12).unwrap_err().0,
            "solana_mint_rate"
        );
        submit(&mut ledger, &route, &values, 13).unwrap();
        values[235] += 1;
        assert_eq!(
            submit(&mut ledger, &route, &values, 16).unwrap_err().0,
            "solana_mint_cap"
        );
        assert_eq!(ledger.vault_bridge_receipts.len(), 2);
    }

    #[test]
    fn solana_expiry_and_exclusion_are_mutually_exclusive_with_credit() {
        let (genesis, mut ledger, mut route, mut values, _) = setup_root_genesis([0xab; 32]);
        let pins = route.profile.solana.as_mut().unwrap();
        pins.safety = Some(limits());
        let mut receipt = b"PFSOLRC2".to_vec();
        receipt.extend(hex_to_bytes(&pins.route_binding).unwrap());
        receipt.extend_from_slice(&values[235 + 64..]);
        receipt[80..88].copy_from_slice(b"PFEXP001");
        receipt[88..96].copy_from_slice(&11u64.to_le_bytes());
        values[235 + 104..235 + 136].copy_from_slice(&receipt[80..112]);
        let address = [10; 32];
        let id = pfusdc_sol_ingress_program::deposit_id(&[7; 32], &address, &receipt);
        values[235..267].copy_from_slice(&id);
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        let op = SolanaProofOperation {
            submitter: format!("pf{}", "ab".repeat(32)),
            proof_kind: postfiat_types::SOLANA_EXCLUSION_PROOF.into(),
            profile_hash: route.profile.profile_hash().unwrap(),
            proof: receipt,
            public_values: address.to_vec(),
        };
        op.validate().unwrap();
        let rules = AssetExecutionCompatibility::strict()
            .with_pfusdc_arc_recovery_v1_activation_height(None, Some(10));
        let exclude = |l: &mut LedgerState, h, compatibility| {
            apply_proof(&genesis, l, &op, h, compatibility, &[], &mut Vec::new())
        };
        let mut admitted = ledger.clone();
        credit(&genesis, &mut admitted, &route, &values).unwrap();
        assert_eq!(
            exclude(&mut admitted, 11, rules).unwrap_err().0,
            "solana_deposit_consumed"
        );
        assert_eq!(
            exclude(&mut ledger, 10, rules).unwrap_err().0,
            "invalid_solana_exclusion"
        );
        assert_eq!(
            exclude(&mut ledger, 11, AssetExecutionCompatibility::strict())
                .unwrap_err()
                .0,
            "solana_exclusion_disabled"
        );
        let submit = |l: &mut LedgerState, r: &SolanaRouteState| {
            credit_verified(
                &genesis,
                l,
                r,
                &r.profile.profile_hash().unwrap(),
                &values,
                11,
                rules,
                &[],
                &mut Vec::new(),
            )
        };
        assert_eq!(
            submit(&mut ledger, &route).unwrap_err().0,
            "solana_deposit_expired"
        );
        exclude(&mut ledger, 11, rules).unwrap();
        assert_eq!(
            exclude(&mut ledger, 12, rules).unwrap_err().0,
            "solana_deposit_consumed"
        );
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
        let leaves = ledger.solana_exclusions_at(11);
        assert_eq!(leaves.len(), 1);
        assert_eq!(leaves[0].deposit_id, bytes_to_hex(&id));
        assert!(ledger.solana_exclusions_at(12).is_empty());
        route.profile.route_epoch += 1;
        assert_eq!(
            submit(&mut ledger, &route).unwrap_err().0,
            "solana_deposit_excluded"
        );
        assert!(ledger.vault_bridge_receipts.is_empty());
    }

    #[test]
    fn solana_hardened_route_disallows_legacy_handoff_tags() {
        let (_, _, mut route, _) = setup();
        let pins = route.profile.solana.as_mut().unwrap();
        assert!(verify_solana_anchor(pins, "postfiat-testnet-1", 4095).is_ok());
        assert!(verify_solana_anchor(pins, "postfiat-testnet-1", 4096).is_err());
        pins.safety = Some(limits());
        let mut journal = pfusdc_sol_ingress_program::handoff::HandoffPublicValues {
            context: pfusdc_sol_ingress_program::handoff::RecorderContext {
                recorder_program: [6; 32],
                slot: 1100,
                shred_version: 50093,
                slots_per_epoch: 100,
                warmup: false,
                epoch: 11,
                trusted_set_hash: [4; 32],
            },
            new_set_hash: [7; 32],
            new_total_stake: 900,
            listed_stake: 720,
            known_key_table_hash: [5; 32],
        }
        .encode();
        route.handoff_successor(&journal).unwrap();
        journal[7] = b'2';
        assert!(route.handoff_successor(&journal).is_err());
        journal[7] = b'1';
        journal.drain(139..147);
        assert!(route.handoff_successor(&journal).is_err());
    }

    fn setup() -> (Genesis, LedgerState, SolanaRouteState, Vec<u8>) {
        setup_on("postfiat-local")
    }

    fn setup_on(chain: &str) -> (Genesis, LedgerState, SolanaRouteState, Vec<u8>) {
        let genesis = Genesis::new(chain);
        let family =
            AssetDefinition::new(&genesis.chain_id, "test-issuer", "pfUSDC", 1, 6).unwrap();
        let client = SolanaLightClient {
            epoch: 10,
            validator_set_hash: "04".repeat(32),
            total_stake: "600".into(),
            known_key_table_hash: "05".repeat(32),
            handoff: None,
        };
        let profile = VaultBridgeRouteProfileV1 {
            schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.into(),
            route_id: SOLANA_USDC_ROUTE.into(),
            asset_id: family.asset_id.clone(),
            source_chain_id: 0,
            vault_address: "07".repeat(32),
            token_address: "08".repeat(32),
            vault_runtime_code_hash: String::new(),
            token_runtime_code_hash: String::new(),
            route_epoch: 1,
            verifier_kind: SOLANA_DEPOSIT_PROOF.into(),
            verifier_program_vkey: format!("0x{}", "01".repeat(32)),
            verifier_policy_hash: String::new(),
            verifier_proof_encoding: postfiat_types::NAV_SP1_PROOF_ENCODING_GROTH16.into(),
            evidence_tier: postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.into(),
            min_attestations: 0,
            minimum_confirmations: 0,
            min_challenge_bond: 0,
            max_proof_bytes: 4096,
            max_public_values_bytes: 16384,
            max_snapshot_age_blocks: 100,
            challenge_window_blocks: 1,
            max_epoch_gap_blocks: 100,
            settle_deadline_blocks: 10,
            activation_height: 10,
            expires_at_height: 1000,
            solana: Some(SolanaRoutePins {
                safety: None,
                genesis_hash: "01".repeat(32),
                route_binding: postfiat_types::solana_deposit_route_binding(
                    &genesis.chain_id,
                    &genesis_hash(&genesis),
                    SOLANA_USDC_ROUTE,
                    &"01".repeat(32),
                    &"07".repeat(32),
                )
                .unwrap(),
                shred_version: 50093,
                handoff_program_vkey: format!("0x{}", "02".repeat(32)),
                slots_per_epoch: 100,
                epoch_warmup: false,
                recorder_program: "06".repeat(32),
                anchor_slot: 1010,
                anchor: client.clone(),
            }),
        };
        let mut values = b"PFSOLDP1".to_vec();
        values.extend([4; 32]);
        values.extend(600u128.to_le_bytes());
        values.push(1);
        values.extend(1011u64.to_le_bytes());
        values.extend([3; 32]);
        values.extend(50093u16.to_le_bytes());
        values.extend([6; 64]);
        values.extend([7; 32]);
        values.extend(hex_to_bytes(&profile.solana.as_ref().unwrap().route_binding).unwrap());
        values.extend(1u32.to_le_bytes());
        values.extend(1u32.to_le_bytes());
        values.extend([9; 32]);
        values.extend([10; 32]);
        values.extend([11; 20]);
        values.extend(5_000_000u64.to_le_bytes());
        values.extend([12; 32]);
        values.extend([13; 32]);
        let route = SolanaRouteState {
            exclusions: Default::default(),
            profile,
            client,
            epoch_history: Default::default(),
        };
        let mut ledger = LedgerState::new(vec![Account::new(
            format!("pf{}", "0b".repeat(20)),
            1000,
            None,
        )]);
        ledger.nav_assets.push(
            NavTrackedAsset::new(
                &family.asset_id,
                &family.issuer,
                &family.issuer,
                "fixture-profile",
                "USDC_ATOMS",
                &family.issuer,
            )
            .unwrap(),
        );
        ledger.asset_definitions.push(family);
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        (genesis, ledger, route, values)
    }

    fn credit(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        route: &SolanaRouteState,
        values: &[u8],
    ) -> Result<(), Rejection> {
        let mut hold_events = Vec::new();
        credit_verified(
            genesis,
            ledger,
            route,
            &route.profile.profile_hash().unwrap(),
            values,
            10,
            AssetExecutionCompatibility::strict(),
            &[],
            &mut hold_events,
        )
    }

    const EXIT_GENESIS: &str = "45296998a6f8e2a784db5d9f95e18fc23f70441a1039446801089879b08c7ef0";
    const EXIT_VAULT: &str = "e2a6fbfcf1e65a0f3e08d400c97d913e3e4eca81f84c814efa0bbcada24aac8b";
    /// The default minimum, the smallest exit burn the chain accepts without a governed value.
    const EXIT_AMOUNT: u64 = postfiat_types::solana_exit::DEFAULT_MIN_WITHDRAWAL_ATOMS;
    const EXIT_MINT: &str = "c6fa7af3bedbad3a3d65f36aabc97431b1bbe4c2d2f6e0e47ca60203452f5d61";

    /// A deposit of the exit family into the shared Solana custody, credited under `revision`.
    /// These tests exercise the second release's rules, so they set it on this thread.
    fn exit_custody_deposit(revision: u32) -> (Genesis, LedgerState) {
        postfiat_types::solana_exit::set_second_release_for_tests(Some(0));
        let (genesis, mut ledger, mut route, mut journal) = setup();
        let family = postfiat_types::solana_exit::FAMILY.to_string();
        ledger.asset_definitions[0].asset_id = family.clone();
        ledger.nav_assets[0].asset_id = family.clone();
        route.profile.asset_id = family;
        route.profile.route_epoch = revision;
        route.profile.vault_address = EXIT_VAULT.into();
        route.profile.token_address = EXIT_MINT.into();
        let pins = route.profile.solana.as_mut().unwrap();
        pins.genesis_hash = EXIT_GENESIS.into();
        pins.route_binding = postfiat_types::solana_deposit_route_binding(
            &genesis.chain_id,
            &genesis_hash(&genesis),
            &route.profile.route_id,
            EXIT_GENESIS,
            EXIT_VAULT,
        )
        .unwrap();
        journal[163..195].copy_from_slice(&hex_to_bytes(EXIT_VAULT).unwrap());
        journal[195..227].copy_from_slice(&hex_to_bytes(&pins.route_binding).unwrap());
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        credit(&genesis, &mut ledger, &route, &journal).unwrap();
        let nav = &mut ledger.nav_assets[0];
        nav.finalized_epoch = 1;
        nav.finalized_reserve_packet_hash = "aa".repeat(48);
        nav.nav_per_unit = 1_000_000;
        (genesis, ledger)
    }

    /// A Solana exit deposit credited with the asset gate active at height
    /// 1: the burner holds an implicit line.
    fn gated_exit_deposit() -> (Genesis, LedgerState) {
        gated_exit_deposit_at(9)
    }

    /// `gated_exit_deposit` into the custody bucket of route `revision`.
    fn gated_exit_deposit_at(revision: u32) -> (Genesis, LedgerState) {
        postfiat_types::solana_exit::set_second_release_for_tests(Some(0));
        let (genesis, mut ledger, mut route, mut journal) = setup();
        let family = postfiat_types::solana_exit::FAMILY.to_string();
        ledger.asset_definitions[0].asset_id = family.clone();
        ledger.nav_assets[0].asset_id = family.clone();
        route.profile.asset_id = family;
        route.profile.route_epoch = revision;
        route.profile.vault_address = EXIT_VAULT.into();
        route.profile.token_address = EXIT_MINT.into();
        let pins = route.profile.solana.as_mut().unwrap();
        pins.genesis_hash = EXIT_GENESIS.into();
        pins.route_binding = postfiat_types::solana_deposit_route_binding(
            &genesis.chain_id,
            &genesis_hash(&genesis),
            &route.profile.route_id,
            EXIT_GENESIS,
            EXIT_VAULT,
        )
        .unwrap();
        journal[163..195].copy_from_slice(&hex_to_bytes(EXIT_VAULT).unwrap());
        journal[195..227].copy_from_slice(&hex_to_bytes(&pins.route_binding).unwrap());
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        let gate =
            AssetExecutionCompatibility::strict().with_asset_gate_v1_activation_height(Some(1));
        credit_verified(
            &genesis,
            &mut ledger,
            &route,
            &route.profile.profile_hash().unwrap(),
            &journal,
            10,
            gate,
            &[],
            &mut Vec::new(),
        )
        .unwrap();
        let nav = &mut ledger.nav_assets[0];
        nav.finalized_epoch = 1;
        nav.finalized_reserve_packet_hash = "aa".repeat(48);
        nav.nav_per_unit = 1_000_000;
        (genesis, ledger)
    }

    /// Point 7 (B03): with the asset gate active, a Solana deposit makes an
    /// implicit line; burning all of it must keep that line while the burn is
    /// pending, so a cancelled burn is refunded to it.
    #[test]
    fn a_full_solana_burn_keeps_its_refund_line_under_the_asset_gate() {
        let (genesis, mut ledger) = gated_exit_deposit();
        let bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let line = ledger.trustlines[0].clone();
        assert!(!line.authorized && line.reserve_paid == 0, "implicit line");
        let compatibility = open_exit().with_asset_gate_v1_activation_height(Some(1));
        exit_burn_with(
            &genesis,
            &mut ledger,
            &bucket,
            line.balance,
            exit_destination(),
            compatibility,
        )
        .unwrap();
        let kept = ledger
            .trustline_for_account_asset(&line.account, &line.asset_id)
            .expect("the pending burn keeps its line");
        assert_eq!(kept.balance, 0);
        let packet = ledger
            .vault_bridge_redemptions
            .last()
            .unwrap()
            .withdrawal_packet_hash
            .clone();
        refund_cancelled_solana_burn(
            &mut ledger,
            &genesis.chain_id,
            &packet,
            &"6e".repeat(48),
            21,
        )
        .expect("the cancelled burn is refunded");
        assert_eq!(
            ledger
                .trustline_for_account_asset(&line.account, &line.asset_id)
                .unwrap()
                .balance,
            line.balance
        );
    }

    /// Once the asset gate is active, settling the last pending burn of an
    /// implicit line prunes the emptied line; supply and the exit accounting
    /// are those of the same settlement without the gate.
    #[test]
    fn a_settled_full_burn_prunes_its_empty_implicit_line_under_the_asset_gate() {
        let (genesis, mut ledger) = gated_exit_deposit();
        let bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let line = ledger.trustlines[0].clone();
        assert!(!line.authorized && line.reserve_paid == 0, "implicit line");
        let gate = open_exit().with_asset_gate_v1_activation_height(Some(1));
        exit_burn_with(
            &genesis,
            &mut ledger,
            &bucket,
            line.balance,
            exit_destination(),
            gate,
        )
        .unwrap();
        let packet = ledger.vault_bridge_redemptions[0]
            .withdrawal_packet_hash
            .clone();
        let mut ungated = ledger.clone();
        settle_governed_solana_payout(
            &mut ungated,
            &genesis.chain_id,
            &packet,
            &"5e".repeat(48),
            21,
            true,
        )
        .unwrap();
        assert!(
            ungated
                .trustline_for_account_asset(&line.account, &line.asset_id)
                .is_some(),
            "without the gate the settlement keeps the line, as since 24 November"
        );
        settle_governed_solana_payout_with_compatibility(
            &mut ledger,
            &genesis.chain_id,
            &packet,
            &"5e".repeat(48),
            21,
            true,
            gate,
        )
        .unwrap();
        assert!(ledger
            .trustline_for_account_asset(&line.account, &line.asset_id)
            .is_none());
        assert_eq!(
            ledger.vault_bridge_redemptions[0].state,
            postfiat_types::VAULT_BRIDGE_REDEMPTION_STATE_SETTLED
        );
        let accounting = |ledger: &LedgerState| {
            (
                crate::issued_asset_supply(ledger, &line.asset_id),
                crate::SolanaExitAccounting::read(&genesis.chain_id, ledger, &[], true),
            )
        };
        assert_eq!(accounting(&ledger), accounting(&ungated));
        ungated
            .trustlines
            .retain(|kept| !(kept.account == line.account && kept.asset_id == line.asset_id));
        assert_eq!(ledger, ungated, "the pruned line is the only difference");
    }

    /// A second pending burn on the same implicit line keeps it until that
    /// burn settles too.
    #[test]
    fn a_second_pending_burn_keeps_the_implicit_line_until_it_settles() {
        let (genesis, mut ledger) = gated_exit_deposit();
        let bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let line = ledger.trustlines[0].clone();
        assert!(line.balance >= 2 * EXIT_AMOUNT, "{}", line.balance);
        let gate = open_exit().with_asset_gate_v1_activation_height(Some(1));
        for (sequence, amount) in [(1, EXIT_AMOUNT), (2, line.balance - EXIT_AMOUNT)] {
            exit_burn_at(
                &genesis,
                &mut ledger,
                &bucket,
                amount,
                exit_destination(),
                gate,
                sequence,
            )
            .unwrap();
        }
        let packets = ledger
            .vault_bridge_redemptions
            .iter()
            .map(|redemption| redemption.withdrawal_packet_hash.clone())
            .collect::<Vec<_>>();
        assert_eq!(packets.len(), 2);
        for (index, packet) in packets.iter().enumerate() {
            settle_governed_solana_payout_with_compatibility(
                &mut ledger,
                &genesis.chain_id,
                packet,
                &format!("{index}e").repeat(48),
                21,
                true,
                gate,
            )
            .unwrap();
            let kept = ledger.trustline_for_account_asset(&line.account, &line.asset_id);
            if index == 0 {
                assert_eq!(
                    kept.expect("the other pending burn keeps the line").balance,
                    0
                );
            } else {
                assert!(kept.is_none());
            }
        }
    }

    /// RR03: one owner fully burns two source series (two custody buckets)
    /// of one family. Under the asset gate each series' empty implicit line
    /// is kept only while its own burn is pending, and pruned when that burn
    /// settles, whatever the other burn's state.
    #[test]
    fn two_series_pending_burns_prune_each_line_when_its_own_burn_settles() {
        let (genesis, mut ledger) = gated_exit_deposit_at(8);
        let first_line = ledger.trustlines[0].clone();
        let first_bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let mut route = ledger.solana_route.clone().unwrap();
        route.profile.route_epoch = 9;
        let (_, _, _, mut journal) = setup();
        journal[163..195].copy_from_slice(&hex_to_bytes(EXIT_VAULT).unwrap());
        journal[195..227].copy_from_slice(
            &hex_to_bytes(&route.profile.solana.as_ref().unwrap().route_binding).unwrap(),
        );
        // A different deposit ID and transaction signature, same owner.
        journal[99..163].fill(21);
        journal[235..267].fill(22);
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        let gate = open_exit().with_asset_gate_v1_activation_height(Some(1));
        credit_verified(
            &genesis,
            &mut ledger,
            &route,
            &route.profile.profile_hash().unwrap(),
            &journal,
            11,
            gate,
            &[],
            &mut Vec::new(),
        )
        .unwrap();
        let second_line = ledger
            .trustlines
            .iter()
            .find(|line| line.asset_id != first_line.asset_id)
            .unwrap()
            .clone();
        let second_bucket = ledger
            .vault_bridge_bucket_states
            .iter()
            .find(|bucket| bucket.bucket_id != first_bucket)
            .unwrap()
            .bucket_id
            .clone();
        assert_eq!(second_line.account, first_line.account);
        ledger.nav_assets[0].finalized_epoch = 1;
        ledger.nav_assets[0].finalized_reserve_packet_hash = "aa".repeat(48);
        ledger.nav_assets[0].nav_per_unit = 1_000_000;
        for (sequence, bucket, line) in [
            (1, &first_bucket, &first_line),
            (2, &second_bucket, &second_line),
        ] {
            exit_burn_at(
                &genesis,
                &mut ledger,
                bucket,
                line.balance,
                exit_destination(),
                gate,
                sequence,
            )
            .unwrap();
        }
        let packets = ledger
            .vault_bridge_redemptions
            .iter()
            .map(|redemption| redemption.withdrawal_packet_hash.clone())
            .collect::<Vec<_>>();
        assert_eq!(packets.len(), 2);
        let present = |ledger: &LedgerState, line: &postfiat_types::TrustLine| {
            ledger
                .trustline_for_account_asset(&line.account, &line.asset_id)
                .is_some()
        };
        assert!(present(&ledger, &first_line) && present(&ledger, &second_line));

        settle_governed_solana_payout_with_compatibility(
            &mut ledger,
            &genesis.chain_id,
            &packets[0],
            &"1e".repeat(48),
            21,
            true,
            gate,
        )
        .unwrap();
        assert!(!present(&ledger, &first_line), "its own burn has settled");
        assert!(present(&ledger, &second_line), "its burn is still pending");

        settle_governed_solana_payout_with_compatibility(
            &mut ledger,
            &genesis.chain_id,
            &packets[1],
            &"2e".repeat(48),
            22,
            true,
            gate,
        )
        .unwrap();
        assert!(ledger
            .vault_bridge_redemptions
            .iter()
            .all(|redemption| redemption.state
                == postfiat_types::VAULT_BRIDGE_REDEMPTION_STATE_SETTLED));
        assert!(!present(&ledger, &first_line) && !present(&ledger, &second_line));
    }

    /// The compatibility a governed, open Solana exit gives the burn path.
    fn open_exit() -> AssetExecutionCompatibility {
        let mut compatibility = AssetExecutionCompatibility::strict()
            .with_pfusdc_source_series_activation_height(Some(0));
        compatibility.solana_exit_heights = Some((0, u64::MAX));
        compatibility.solana_exit_open_height = Some(0);
        compatibility
    }

    fn exit_burn(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        bucket_id: &str,
        amount_atoms: u64,
        destination_ref: String,
    ) -> Result<(), Rejection> {
        exit_burn_with(
            genesis,
            ledger,
            bucket_id,
            amount_atoms,
            destination_ref,
            open_exit(),
        )
    }

    fn exit_burn_with(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        bucket_id: &str,
        amount_atoms: u64,
        destination_ref: String,
        compatibility: AssetExecutionCompatibility,
    ) -> Result<(), Rejection> {
        exit_burn_at(
            genesis,
            ledger,
            bucket_id,
            amount_atoms,
            destination_ref,
            compatibility,
            1,
        )
    }

    fn exit_burn_at(
        genesis: &Genesis,
        ledger: &mut LedgerState,
        bucket_id: &str,
        amount_atoms: u64,
        destination_ref: String,
        compatibility: AssetExecutionCompatibility,
        sequence: u64,
    ) -> Result<(), Rejection> {
        let owner = ledger.trustlines[0].account.clone();
        let operation = VaultBridgeBurnToRedeemOperation {
            venue: None,
            owner: owner.clone(),
            issuer: ledger.nav_assets[0].issuer.clone(),
            asset_id: ledger.nav_assets[0].asset_id.clone(),
            bucket_id: bucket_id.into(),
            amount_atoms,
            epoch: 1,
            reserve_packet_hash: "aa".repeat(48),
            destination_ref,
        };
        let transaction = SignedAssetTransaction {
            unsigned: postfiat_types::UnsignedAssetTransaction {
                everyday_intent: None,
                root_business: None,
                chain_id: genesis.chain_id.clone(),
                genesis_hash: genesis_hash(genesis),
                protocol_version: genesis.protocol_version,
                address_namespace: ADDRESS_NAMESPACE.to_string(),
                transaction_kind: VAULT_BRIDGE_BURN_TO_REDEEM_TRANSACTION_KIND.to_string(),
                signature_algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
                source: owner,
                fee: 0,
                sequence,
                operation: AssetTransactionOperation::VaultBridgeBurnToRedeem(operation.clone()),
            },
            algorithm_id: ML_DSA_65_ALGORITHM.to_string(),
            public_key_hex: String::new(),
            signature_hex: String::new(),
        };
        apply_vault_bridge_burn_to_redeem(
            genesis,
            ledger,
            &transaction,
            &operation,
            20,
            compatibility,
            &[],
        )
    }

    include!("solana_exit_first_release_cases.rs");
    include!("solana_exit_release_height_cases.rs");

    /// `release_height_cases::outcomes()` run on origin/main a720cc80f: the issuer-payment
    /// refusal, the closed-outside-interval refusal and the transparent supply-delta check at
    /// 1840, 1841 and 1842 on the WAN genesis.
    const RELEASE_HEIGHT_GOLDEN: [(&str, &str, &str); 12] = [
        (
            "issuer_payment@1840",
            "accepted",
            "ab1d71a239b489b9d7103d5caeda8f1c7145b946c82b9553c24b0b1802bd391a0a4840e5c4b13ed69507b3a36752d99f",
        ),
        (
            "ungoverned_exit_burn@1840",
            "missing_vault_bridge_pinned_profile: vault bridge lifecycle references a source/policy profile that is not registered",
            "055e800dc33535397cdc759751e30e99e8b77856ee3c37cf3b63b3c8d0dcabab71589e753273b65e090d6b1c87b84831",
        ),
        (
            "governed_exit_burn@1840",
            "accepted",
            "2e697b100a544d7cee80621f05e18292e3d8c4b2b126c362f11f4f7e26bf0328b086143bfa4457d56b3443641d8493e9",
        ),
        (
            "transparent_burn@1840",
            "false: invalid_asset_state: asset.asset_id does not match chain, issuer, code, and version",
            "88719d7679b5e9490e4e09dfc85da62d5960823b7742c3d30704cfb3ca5ef0e57495e7960dbc2b017bc3e5dd1cca8ef6",
        ),
        (
            "issuer_payment@1841",
            "solana_exit_issuer_payment_disabled: revision-8 issuer payments cannot create redeemable claims",
            "5e2caa8624f9e9fb5e489572500ec53cfe462244d429a33fb1f459caaabda40fce434c3c3985d027d5385e9957ce2eaf",
        ),
        (
            "ungoverned_exit_burn@1841",
            "solana_exit_burns_closed: Solana exit burns are closed outside the governed descriptor interval",
            "055e800dc33535397cdc759751e30e99e8b77856ee3c37cf3b63b3c8d0dcabab71589e753273b65e090d6b1c87b84831",
        ),
        (
            "governed_exit_burn@1841",
            "accepted",
            "5e6147c9cf5c6c5467f1331b5db6ada8118042ee9b33845ad4cab83788a4840e103e3bd3ecdce6982e28eb7c0fab5b98",
        ),
        (
            "transparent_burn@1841",
            "false: solana_exit_unmatched_supply_change: revision-8 supply change -1 requires matching outstanding and counted backing (outstanding change 0, counted change 0)",
            "88719d7679b5e9490e4e09dfc85da62d5960823b7742c3d30704cfb3ca5ef0e57495e7960dbc2b017bc3e5dd1cca8ef6",
        ),
        (
            "issuer_payment@1842",
            "solana_exit_issuer_payment_disabled: revision-8 issuer payments cannot create redeemable claims",
            "5e2caa8624f9e9fb5e489572500ec53cfe462244d429a33fb1f459caaabda40fce434c3c3985d027d5385e9957ce2eaf",
        ),
        (
            "ungoverned_exit_burn@1842",
            "solana_exit_burns_closed: Solana exit burns are closed outside the governed descriptor interval",
            "055e800dc33535397cdc759751e30e99e8b77856ee3c37cf3b63b3c8d0dcabab71589e753273b65e090d6b1c87b84831",
        ),
        (
            "governed_exit_burn@1842",
            "accepted",
            "f648ee88ace441ff9f824301f437950eb28f09bb84d0618086cf78e76353d1db726b7188e79f1f0b4eac2a3bdc01f869",
        ),
        (
            "transparent_burn@1842",
            "false: solana_exit_unmatched_supply_change: revision-8 supply change -1 requires matching outstanding and counted backing (outstanding change 0, counted change 0)",
            "88719d7679b5e9490e4e09dfc85da62d5960823b7742c3d30704cfb3ca5ef0e57495e7960dbc2b017bc3e5dd1cca8ef6",
        ),
    ];

    #[test]
    fn unset_second_release_matches_the_first_release_around_its_height() {
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        let golden: Vec<(String, String, String)> = RELEASE_HEIGHT_GOLDEN
            .iter()
            .map(|(n, v, d)| (n.to_string(), v.to_string(), d.to_string()))
            .collect();
        let outcomes = release_height_cases::outcomes();
        assert_eq!(outcomes, golden);
    }

    /// `first_release_cases::outcomes()` run on origin/main a720cc80f, the live first release.
    const FIRST_RELEASE_GOLDEN: [(&str, &str, &str); 6] = [
        (
            "r8_burn",
            "accepted",
            "97ce70d8d26f9a408615c659545a081a10f76186a9d5659d087c2b67f7553aae5428fbdd886d6b2aee48520ccad80004",
        ),
        (
            "r9_burn",
            "missing_vault_bridge_pinned_profile: vault bridge lifecycle references a source/policy profile that is not registered",
            "fd2f3f30bc0441db7daff96d4e1cbad509bef20f95a2d3e14b713028eec03ef4b40aa4914a15039f83d8d826de014ca9",
        ),
        (
            "r8_off_curve_owner",
            "accepted",
            "02aca8fdd75a949613c3b3efbd4514ad33503e52aa26f5e97168c85165167de454e7436352e1d5e8ece4884d67ca7dfc",
        ),
        (
            "r8_below_minimum",
            "accepted",
            "6c4a59f4bff1034ef2080f6f04dca3e6ce9b1bf20e1238d3036da7a8fa05fa6ec5a9b191e1d0b9c89b118b76cdc3f82b",
        ),
        (
            "r9_below_minimum_off_curve",
            "missing_vault_bridge_pinned_profile: vault bridge lifecycle references a source/policy profile that is not registered",
            "fd2f3f30bc0441db7daff96d4e1cbad509bef20f95a2d3e14b713028eec03ef4b40aa4914a15039f83d8d826de014ca9",
        ),
        (
            "r8_unreconciled",
            "solana_exit_supply_mismatch: revision-8 series supply 5000001 differs from bucket outstanding 5000000",
            "d11cd8620c318be4d8805dd777d00e98940212ae26683aed53c1f60b457eeac4ff051cb540c90109e67b2416dc6e82ef",
        ),
    ];

    fn first_release_outcomes() -> Vec<(&'static str, String, String)> {
        first_release_cases::outcomes()
    }

    fn golden() -> Vec<(&'static str, String, String)> {
        FIRST_RELEASE_GOLDEN
            .iter()
            .map(|(n, v, d)| (*n, v.to_string(), d.to_string()))
            .collect()
    }

    #[test]
    fn unset_second_release_burns_exactly_as_the_first_release() {
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        assert_eq!(first_release_outcomes(), golden());
    }

    #[test]
    fn second_release_burn_rules_start_at_its_height() {
        // The cases burn at block 20: a second release at 21 has not started.
        postfiat_types::solana_exit::set_second_release_for_tests(Some(21));
        assert_eq!(first_release_outcomes(), golden());
        postfiat_types::solana_exit::set_second_release_for_tests(Some(20));
        let second = first_release_outcomes();
        postfiat_types::solana_exit::set_second_release_for_tests(None);
        let verdict = |name: &str| {
            let row = second.iter().find(|(n, _, _)| *n == name).unwrap();
            row.1.split(':').next().unwrap().to_string()
        };
        // Revision 8 burns as before, with the same ledger.
        assert_eq!(second[0], golden()[0]);
        assert_eq!(verdict("r9_burn"), "accepted");
        assert_eq!(
            verdict("r8_off_curve_owner"),
            "solana_exit_destination_not_wallet"
        );
        assert_eq!(verdict("r8_below_minimum"), "solana_exit_below_minimum");
        assert_eq!(
            verdict("r9_below_minimum_off_curve"),
            "solana_exit_destination_not_wallet"
        );
        assert_eq!(verdict("r8_unreconciled"), "solana_exit_supply_mismatch");
        let unreconciled = &second
            .iter()
            .find(|(n, _, _)| *n == "r8_unreconciled")
            .unwrap()
            .1;
        assert!(unreconciled.contains("in bucket"), "{unreconciled}");
    }

    fn exit_destination() -> String {
        format!("solana-spl:{EXIT_GENESIS}:{}", "ce".repeat(32))
    }

    #[test]
    fn every_solana_revision_of_the_custody_redeems_through_the_exit() {
        for revision in [3, 9] {
            let (genesis, mut ledger) = exit_custody_deposit(revision);
            let bucket = ledger.vault_bridge_bucket_states[0].clone();
            assert_ne!(bucket.bucket_id, postfiat_types::solana_exit::BUCKET);
            let line = ledger.trustlines[0].clone();
            assert_eq!(
                line.asset_id,
                postfiat_types::solana_source_series_id(
                    &genesis.chain_id,
                    &bucket.asset_id,
                    &bucket.bucket_id
                )
            );
            exit_burn(
                &genesis,
                &mut ledger,
                &bucket.bucket_id,
                EXIT_AMOUNT,
                exit_destination(),
            )
            .unwrap_or_else(|e| panic!("revision {revision}: {e:?}"));
            let after = ledger.vault_bridge_bucket(&bucket.bucket_id).unwrap();
            assert_eq!(ledger.trustlines[0].balance, line.balance - EXIT_AMOUNT);
            assert_eq!(
                after.outstanding_vault_bridge_atoms,
                bucket.outstanding_vault_bridge_atoms - EXIT_AMOUNT
            );
            assert_eq!(
                after.redemption_queue_atoms,
                bucket.redemption_queue_atoms + EXIT_AMOUNT
            );
            let redemption = ledger.vault_bridge_redemptions.last().unwrap().clone();
            assert_eq!(redemption.bucket_id, bucket.bucket_id);
            assert_eq!(
                redemption.withdrawal_packet.source_bucket_id,
                bucket.bucket_id
            );
            assert_eq!(
                redemption.withdrawal_packet.source_chain_id,
                postfiat_types::SOLANA_EGRESS_PACKET_CHAIN
            );
            // Settlement retires the burn against its own bucket.
            settle_governed_solana_payout(
                &mut ledger,
                &genesis.chain_id,
                &redemption.withdrawal_packet_hash,
                &"5e".repeat(48),
                21,
                true,
            )
            .unwrap_or_else(|e| panic!("revision {revision} settlement: {e}"));
            let settled = ledger.vault_bridge_bucket(&bucket.bucket_id).unwrap();
            assert_eq!(
                settled.redemption_queue_atoms,
                bucket.redemption_queue_atoms
            );
            assert_eq!(
                settled.counted_value_atoms,
                bucket.counted_value_atoms - EXIT_AMOUNT
            );
        }
    }

    #[test]
    fn a_cancelled_burn_is_refunded_once_in_its_own_series_and_bucket() {
        let (genesis, mut ledger) = exit_custody_deposit(9);
        let bucket = ledger.vault_bridge_bucket_states[0].clone();
        let line = ledger.trustlines[0].clone();
        let supply = |l: &LedgerState| crate::issued_asset_supply(l, &line.asset_id).unwrap();
        let supply_before = supply(&ledger);
        exit_burn(
            &genesis,
            &mut ledger,
            &bucket.bucket_id,
            EXIT_AMOUNT,
            exit_destination(),
        )
        .unwrap();
        let packet = ledger
            .vault_bridge_redemptions
            .last()
            .unwrap()
            .withdrawal_packet_hash
            .clone();
        assert_eq!(supply(&ledger), supply_before - EXIT_AMOUNT);
        let refund = "6e".repeat(48);
        assert!(refund_cancelled_solana_burn(
            &mut ledger,
            &genesis.chain_id,
            &"77".repeat(48),
            &refund,
            21
        )
        .is_err());
        refund_cancelled_solana_burn(&mut ledger, &genesis.chain_id, &packet, &refund, 21).unwrap();
        // The burner holds the amount again, in the same series; the bucket's sums are as before.
        let after = ledger.vault_bridge_bucket(&bucket.bucket_id).unwrap();
        assert_eq!(ledger.trustlines[0].balance, line.balance);
        assert_eq!(ledger.trustlines[0].asset_id, line.asset_id);
        assert_eq!(
            after.outstanding_vault_bridge_atoms,
            bucket.outstanding_vault_bridge_atoms
        );
        assert_eq!(after.redemption_queue_atoms, bucket.redemption_queue_atoms);
        assert_eq!(after.counted_value_atoms, bucket.counted_value_atoms);
        assert_eq!(supply(&ledger), supply_before);
        assert_eq!(supply(&ledger), after.outstanding_vault_bridge_atoms);
        let red = ledger.vault_bridge_redemptions.last().unwrap();
        assert_eq!(
            red.state,
            postfiat_types::VAULT_BRIDGE_REDEMPTION_STATE_REFUNDED
        );
        assert_eq!(
            (red.settled_atoms, red.settlement_receipt_hash.as_str()),
            (0, refund.as_str())
        );
        red.validate_for_chain(&genesis.chain_id).unwrap();
        // A second refund, and a payout settlement after the refund, change nothing.
        let before = ledger.clone();
        assert!(
            refund_cancelled_solana_burn(&mut ledger, &genesis.chain_id, &packet, &refund, 22)
                .is_err()
        );
        assert!(settle_governed_solana_payout(
            &mut ledger,
            &genesis.chain_id,
            &packet,
            &"5e".repeat(48),
            22,
            true
        )
        .is_err());
        assert_eq!(ledger, before);
    }

    #[test]
    fn a_paid_burn_cannot_be_refunded() {
        let (genesis, mut ledger) = exit_custody_deposit(9);
        let bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        exit_burn(
            &genesis,
            &mut ledger,
            &bucket,
            EXIT_AMOUNT,
            exit_destination(),
        )
        .unwrap();
        let packet = ledger
            .vault_bridge_redemptions
            .last()
            .unwrap()
            .withdrawal_packet_hash
            .clone();
        settle_governed_solana_payout(
            &mut ledger,
            &genesis.chain_id,
            &packet,
            &"5e".repeat(48),
            21,
            true,
        )
        .unwrap();
        let before = ledger.clone();
        assert!(refund_cancelled_solana_burn(
            &mut ledger,
            &genesis.chain_id,
            &packet,
            &"6e".repeat(48),
            22
        )
        .is_err());
        assert_eq!(ledger, before);
    }

    #[test]
    fn solana_exit_refuses_owners_that_are_not_wallets() {
        let (genesis, mut ledger) = exit_custody_deposit(9);
        let bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let before = ledger.clone();
        for owner in [
            // AhmUaCijypvcbYMDxeXVbUPqjPX1tiHfLH6NWkYnQTCi, the USDC custody token account.
            "902ab403a58407aed4a100bf03f5e6e982f8a433ff7f0c98c8114e346ba96857",
            // FQe34dCQg9m6yEW6NjbjoR8LfWwKGLX2hBvTdY2Lu6s1, the verifier's light PDA.
            "d611da10ce47786f6bc97c0b046215f672a398a70da4525c38ec14808dd41ab8",
        ] {
            let destination = format!("solana-spl:{EXIT_GENESIS}:{owner}");
            assert_eq!(
                exit_burn(&genesis, &mut ledger, &bucket, EXIT_AMOUNT, destination)
                    .unwrap_err()
                    .0,
                "solana_exit_destination_not_wallet"
            );
            assert_eq!(ledger, before);
        }
        // The identity, small-order points and non-canonical encodings are no wallet keys.
        let p_minus_1 = format!("ec{}7f", "ff".repeat(30));
        let p = format!("ed{}7f", "ff".repeat(30));
        let p_plus_1 = format!("ee{}7f", "ff".repeat(30));
        let identity = format!("01{}", "00".repeat(31));
        for owner in [identity, p_minus_1, p, p_plus_1] {
            let destination = format!("solana-spl:{EXIT_GENESIS}:{owner}");
            assert_eq!(
                exit_burn(&genesis, &mut ledger, &bucket, EXIT_AMOUNT, destination)
                    .unwrap_err()
                    .0,
                "solana_exit_destination_not_wallet",
                "{owner}"
            );
            assert_eq!(ledger, before);
        }
        // An Ed25519 wallet key is accepted.
        exit_burn(
            &genesis,
            &mut ledger,
            &bucket,
            EXIT_AMOUNT,
            exit_destination(),
        )
        .unwrap();
    }

    #[test]
    fn solana_exit_refuses_a_burn_below_the_minimum_before_any_debit() {
        let (genesis, mut ledger) = exit_custody_deposit(9);
        let bucket = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let before = ledger.clone();
        assert_eq!(
            exit_burn(&genesis, &mut ledger, &bucket, 299_999, exit_destination())
                .unwrap_err()
                .0,
            "solana_exit_below_minimum"
        );
        assert_eq!(ledger, before);
        exit_burn(&genesis, &mut ledger, &bucket, 300_000, exit_destination()).unwrap();
        // A governed lower minimum admits the 0.02 USDC canary amount.
        let mut ledger = before;
        let mut lowered = open_exit();
        lowered.solana_exit_min_atoms = 20_000;
        exit_burn_with(
            &genesis,
            &mut ledger,
            &bucket,
            20_000,
            exit_destination(),
            lowered,
        )
        .unwrap();
    }

    #[test]
    fn solana_exit_supply_checks_cover_a_revision_9_bucket_like_revision_8() {
        let (genesis, mut ledger) = exit_custody_deposit(9);
        let chain = genesis.chain_id.clone();
        let bucket = ledger.vault_bridge_bucket_states[0].clone();
        assert_ne!(bucket.bucket_id, postfiat_types::solana_exit::BUCKET);
        let series = ledger.trustlines[0].asset_id.clone();
        // The revision-9 series is recognised as a covered custody series.
        assert_eq!(
            solana_exit_series_bucket(&chain, &ledger, &series, true),
            Some(bucket.bucket_id.clone())
        );
        assert_eq!(solana_exit_series_bucket(&chain, &ledger, "00", true), None);
        // Its series supply reconciles with its own bucket, and revision 8 stays covered.
        let claims = SolanaExitAccounting::read(&chain, &ledger, &[], true).unwrap();
        let own = claims.bucket(&bucket.bucket_id).unwrap();
        assert_eq!(
            (own.series_id.as_str(), own.supply),
            (series.as_str(), bucket.outstanding_vault_bridge_atoms)
        );
        assert!(claims.bucket(postfiat_types::solana_exit::BUCKET).is_some());
        claims.require_reconciled().unwrap();
        // An Orchard balance of the series counts as supply, as for revision 8.
        let orchard = [AssetOrchardAssetBalance {
            asset_id: series.clone(),
            ingress_total: 1,
            egress_total: 0,
            live_total: 1,
        }];
        let shielded = SolanaExitAccounting::read(&chain, &ledger, &orchard, true).unwrap();
        let error = shielded.require_reconciled().unwrap_err();
        assert_eq!(error.0, "solana_exit_supply_mismatch");
        assert!(error.1.contains(&bucket.bucket_id), "{}", error.1);
        // A supply change without matching outstanding is refused; a paired credit with
        // matching outstanding and counted backing passes.
        let mut grown = ledger.clone();
        grown.trustlines[0].balance += 1;
        let after = SolanaExitAccounting::read(&chain, &grown, &[], true).unwrap();
        assert_eq!(
            claims.verify_change(&after).unwrap_err().0,
            "solana_exit_unmatched_supply_change"
        );
        let mut backed = ledger.clone();
        let b = backed
            .vault_bridge_bucket_states
            .iter_mut()
            .find(|b| b.bucket_id == bucket.bucket_id)
            .unwrap();
        b.outstanding_vault_bridge_atoms += 1;
        b.counted_value_atoms += 1;
        let mut after = SolanaExitAccounting::read(&chain, &backed, &[], true).unwrap();
        after.credit(&series, 1).unwrap();
        claims.verify_change(&after).unwrap();
        // A burn from an unreconciled revision-9 bucket is refused before any debit.
        ledger.trustlines[0].balance -= 1;
        let before = ledger.clone();
        let refused = exit_burn(
            &genesis,
            &mut ledger,
            &bucket.bucket_id,
            EXIT_AMOUNT,
            exit_destination(),
        );
        assert_eq!(refused.unwrap_err().0, "solana_exit_supply_mismatch");
        assert_eq!(ledger, before);
    }

    #[test]
    fn solana_exit_keeps_each_bucket_limit_and_refuses_cross_cases() {
        let (genesis, mut ledger) = exit_custody_deposit(9);
        let bucket = ledger.vault_bridge_bucket_states[0].clone();
        // More than the bucket holds, even with a larger series balance. The series
        // supply then exceeds the bucket outstanding, which the supply check refuses
        // before the bucket limit is reached.
        ledger.trustlines[0].balance += 1;
        let before = ledger.clone();
        let over = bucket.outstanding_vault_bridge_atoms + 1;
        assert_eq!(
            exit_burn(
                &genesis,
                &mut ledger,
                &bucket.bucket_id,
                over,
                exit_destination()
            )
            .unwrap_err()
            .0,
            "solana_exit_supply_mismatch"
        );
        assert_eq!(ledger, before);
        // An EVM destination cannot leave a Solana bucket.
        let evm = format!("evm-erc20:1:0x{}", "22".repeat(20));
        assert!(exit_burn(&genesis, &mut ledger, &bucket.bucket_id, EXIT_AMOUNT, evm).is_err());
        assert_eq!(ledger, before);
        // A Solana bucket of another custody does not exit through this one.
        let (genesis, mut other, _, values) = setup();
        let route = other.solana_route.clone().unwrap();
        credit(&genesis, &mut other, &route, &values).unwrap();
        other.nav_assets[0].finalized_epoch = 1;
        other.nav_assets[0].finalized_reserve_packet_hash = "aa".repeat(48);
        other.nav_assets[0].nav_per_unit = 1_000_000;
        let other_bucket = other.vault_bridge_bucket_states[0].bucket_id.clone();
        let before = other.clone();
        let destination = format!("solana-spl:{}:{}", "01".repeat(32), "ce".repeat(32));
        assert!(exit_burn(
            &genesis,
            &mut other,
            &other_bucket,
            EXIT_AMOUNT,
            destination
        )
        .is_err());
        assert_eq!(other, before);
    }

    #[test]
    fn solana_bridge_route_binding_matches_vault_initialization_bytes() {
        let binding = postfiat_types::solana_deposit_route_binding(
            "postfiat-wan-devnet-2",
            "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9",
            SOLANA_USDC_ROUTE, &"01".repeat(32), &"07".repeat(32),
        ).unwrap();
        assert_eq!(
            binding,
            "69e3b20d329221662ff58b4f8c7060f11fee756a4f9feb02fc337e4a5762d934"
        );
    }

    #[test]
    fn cluster_route_binding_and_backing_agree_with_governance() {
        for route_id in ["solana-devnet-usdc-v1", "solana-local-usdc-v1"] {
            let (genesis, mut ledger, mut route, mut journal) = setup();
            route.profile.route_id = route_id.into();
            let pins = route.profile.solana.as_mut().unwrap();
            pins.route_binding = postfiat_types::solana_deposit_route_binding(
                &genesis.chain_id,
                &genesis_hash(&genesis),
                route_id,
                &pins.genesis_hash,
                &route.profile.vault_address,
            )
            .unwrap();
            journal[195..227].copy_from_slice(&hex_to_bytes(&pins.route_binding).unwrap());
            ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
            credit(&genesis, &mut ledger, &route, &journal).unwrap();
            ledger.validate_asset_state(&genesis.chain_id).unwrap();
            let rows = ledger
                .vault_bridge_route_backing(&route.profile.asset_id)
                .unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].route_id, route_id);
            assert_eq!(rows[0].claims_minted, 5_000_000);
        }
    }

    #[test]
    fn solana_bridge_verified_receipt_credits_the_source_series_and_rejects_replay() {
        let (genesis, mut ledger, route, values) = setup();
        credit(&genesis, &mut ledger, &route, &values).unwrap();
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
        let family_id = &route.profile.asset_id;
        let line = &ledger.trustlines[0];
        assert_ne!(&line.asset_id, family_id);
        let series = ledger.asset_definition(&line.asset_id).unwrap();
        assert_eq!(&series.asset_family_id, family_id);
        assert_eq!(
            series.source_bucket_id,
            ledger.vault_bridge_bucket_states[0].bucket_id
        );
        assert_eq!(line.balance, 5_000_000);
        assert_eq!(ledger.nav_assets[0].circulating_supply, line.balance);
        assert_eq!(
            ledger.vault_bridge_allocations[0].amount_atoms,
            line.balance
        );
        let row = ledger
            .vault_bridge_route_backing(family_id)
            .unwrap()
            .pop()
            .unwrap();
        assert_eq!(
            (
                row.route_id.as_str(),
                row.deposits_verified,
                row.claims_minted
            ),
            (SOLANA_USDC_ROUTE, line.balance, line.balance)
        );
        let before = ledger.clone();
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &values)
                .unwrap_err()
                .0,
            "duplicate_solana_deposit"
        );
        assert_eq!(ledger, before);
    }

    #[test]
    fn solana_bridge_rejects_wrong_set_stake_vault_shred_version_epoch_and_route_binding() {
        let (genesis, mut ledger, route, values) = setup();
        for (offset, code) in [
            (8, "solana_validator_set_mismatch"),
            (40, "solana_validator_set_mismatch"),
            (58, "solana_source_mismatch"),
            (97, "solana_route_mismatch"),
            (163, "solana_source_mismatch"),
            (195, "solana_route_mismatch"),
        ] {
            let mut changed = values.clone();
            changed[offset] ^= 1;
            let before = ledger.clone();
            assert_eq!(
                credit(&genesis, &mut ledger, &route, &changed)
                    .unwrap_err()
                    .0,
                code
            );
            assert_eq!(before, ledger);
        }
    }

    #[test]
    fn solana_bridge_descendant_epoch_selects_the_client_and_preserves_receipt_slot() {
        let (genesis, mut ledger, mut route, mut values) = setup();
        // B=1011 in epoch 10. D=1101 in epoch 11. The authenticated set follows D.
        values[..8].copy_from_slice(b"PFSOLDP2");
        values.extend(1101u64.to_le_bytes());
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &values)
                .unwrap_err()
                .0,
            "solana_source_mismatch"
        );
        route.client.epoch = 11;
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        credit(&genesis, &mut ledger, &route, &values).unwrap();
        let receipt = ledger.vault_bridge_receipts[0]
            .solana_deposit_evidence
            .as_ref()
            .unwrap();
        assert_eq!(receipt.slot, 1011);
        let end = values.len();
        values[end - 8..].copy_from_slice(&1011u64.to_le_bytes());
        assert!(SolanaDepositPublicValues::decode(&values).is_err());
        values[end - 8..].copy_from_slice(&1201u64.to_le_bytes());
        route.client.epoch = 12;
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &values)
                .unwrap_err()
                .0,
            "solana_source_mismatch"
        );
    }

    #[test]
    fn solana_bridge_refuses_partial_extra_and_duplicate_receipts() {
        let (genesis, mut ledger, route, mut values) = setup();
        for invalid in [&values[..234], &values[..values.len() - 1]] {
            assert!(SolanaDepositPublicValues::decode(invalid).is_err());
        }
        values.push(0);
        assert!(SolanaDepositPublicValues::decode(&values).is_err());
        values.pop();
        values.extend_from_within(235..);
        values[227..231].copy_from_slice(&2u32.to_le_bytes());
        values[231..235].copy_from_slice(&2u32.to_le_bytes());
        let before = ledger.clone();
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &values)
                .unwrap_err()
                .0,
            "duplicate_solana_deposit"
        );
        assert_eq!(ledger, before);
    }
    #[test]
    fn solana_bridge_restored_client_must_match_the_anchor_before_its_first_handoff() {
        let (genesis, mut ledger, route, _) = setup();
        let mut substituted = route.clone();
        substituted.client.total_stake = "1".into();
        ledger.solana_route = postfiat_types::ledger_option(Some(substituted));
        assert!(ledger.validate_asset_state(&genesis.chain_id).is_err());
        ledger.solana_route = postfiat_types::ledger_option(Some(route));
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
    }

    #[test]
    fn solana_bridge_handoff_requires_the_current_set_keys_recorder_and_successor_epoch() {
        let (_, _, route, _) = setup();
        let mut journal = b"PFSOLHP1".to_vec();
        journal.extend([6; 32]);
        journal.extend(1100u64.to_le_bytes());
        journal.extend(50093u16.to_le_bytes());
        journal.extend(100u64.to_le_bytes());
        journal.push(0);
        journal.extend(11u64.to_le_bytes());
        journal.extend([4; 32]);
        journal.extend([7; 32]);
        journal.extend(900u64.to_le_bytes());
        journal.extend([5; 32]);
        let next = route.handoff_successor(&journal).unwrap();
        assert_eq!((next.epoch, next.total_stake.as_str()), (11, "900"));
        assert_eq!(next.known_key_table_hash, route.client.known_key_table_hash);
        assert_eq!(next.validator_set_hash, "07".repeat(32));
        for offset in [0, 8, 41, 48, 50, 58, 59, 67, 139] {
            let mut changed = journal.clone();
            changed[offset] ^= 1;
            assert!(route.handoff_successor(&changed).is_err(), "byte {offset}");
        }
        assert!(route.handoff_successor(&journal[..170]).is_err());
        journal.push(0);
        assert!(route.handoff_successor(&journal).is_err());
    }
    #[test]
    fn solana_release_handoff_proofs_advance_two_epochs() {
        let (genesis, mut ledger, mut route, _) = setup();
        let anchor = SolanaLightClient {
            epoch: 5,
            validator_set_hash: "2aaf446972f5d12e0a090aa6c61b337676e54a90f3632524f43863830a57d7e2"
                .into(),
            total_stake: "100".into(),
            known_key_table_hash:
                "ee71934093715c8b6a08168ab84173cd6d910179471d39dd7e5dc16ba7557595".into(),
            handoff: None,
        };
        let pins = route.profile.solana.as_mut().unwrap();
        pins.anchor = anchor.clone();
        pins.anchor_slot = 320;
        pins.slots_per_epoch = 64;
        pins.recorder_program = "11".repeat(32);
        pins.handoff_program_vkey = postfiat_types::SOLANA_RELEASE_HANDOFF_VKEY.into();
        route.client = anchor;
        let hash = route.profile.profile_hash().unwrap();
        ledger.solana_route = postfiat_types::ledger_option(Some(route));
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../node/testdata/solana-bridge/ranked");
        for (epoch, total) in [(6, "100"), (7, "105")] {
            let operation = SolanaProofOperation {
                submitter: format!("pf{}", "0b".repeat(20)),
                profile_hash: hash.clone(),
                proof_kind: postfiat_types::SOLANA_HANDOFF_PROOF.into(),
                proof: std::fs::read(directory.join(format!("epoch-{epoch}.groth16"))).unwrap(),
                public_values: std::fs::read(directory.join(format!("epoch-{epoch}.values")))
                    .unwrap(),
            };
            apply_proof(
                &genesis,
                &mut ledger,
                &operation,
                10,
                AssetExecutionCompatibility::strict(),
                &[],
                &mut Vec::new(),
            )
            .unwrap();
            let client = &ledger.solana_route.as_ref().unwrap().client;
            assert_eq!((client.epoch, client.total_stake.as_str()), (epoch, total));
            assert_eq!(client.handoff.as_ref().unwrap().listed_stake, 100);
            let before = ledger.clone();
            let error = apply_proof(
                &genesis,
                &mut ledger,
                &operation,
                10,
                AssetExecutionCompatibility::strict(),
                &[],
                &mut Vec::new(),
            )
            .unwrap_err();
            assert_eq!(error.0, "invalid_solana_handoff");
            assert_eq!(ledger, before);
        }
        let rotated = ledger.solana_route.as_mut().unwrap();
        let live = rotated.client.clone();
        let anchor = rotated.profile.solana.as_ref().unwrap().anchor.clone();
        rotated.epoch_history.insert(anchor.epoch, anchor);
        let backfill = SolanaProofOperation {
            submitter: format!("pf{}", "0b".repeat(20)),
            profile_hash: hash,
            proof_kind: postfiat_types::SOLANA_HANDOFF_PROOF.into(),
            proof: std::fs::read(directory.join("epoch-6.groth16")).unwrap(),
            public_values: std::fs::read(directory.join("epoch-6.values")).unwrap(),
        };
        apply_proof(
            &genesis,
            &mut ledger,
            &backfill,
            10,
            AssetExecutionCompatibility::strict(),
            &[],
            &mut Vec::new(),
        )
        .unwrap();
        let rotated = ledger.solana_route.as_ref().unwrap();
        assert_eq!(rotated.client, live);
        let six = rotated.client_at(6).unwrap();
        assert_eq!(
            six.validator_set_hash,
            live.handoff.as_ref().unwrap().predecessor_set_hash
        );
        let before = ledger.clone();
        assert!(apply_proof(
            &genesis,
            &mut ledger,
            &backfill,
            10,
            AssetExecutionCompatibility::strict(),
            &[],
            &mut Vec::new(),
        )
        .is_err());
        assert_eq!(ledger, before);
    }

    #[test]
    fn solana_pinned_guest_journals_match_release_admission() {
        use guest::handoff::{HandoffPublicValues, RecorderContext};
        use pfusdc_sol_ingress_program as guest;

        let (_, _, mut route, _) = setup();
        let info: serde_json::Value = serde_json::from_str(include_str!(
            "../../../programs/pfusdc-sol-ingress/program-info.json"
        ))
        .unwrap();
        let handoff_key = info["programs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["kind"] == "handoff")
            .unwrap()["program_vkey"]
            .as_str()
            .unwrap();
        assert_eq!(handoff_key, postfiat_types::SOLANA_RELEASE_HANDOFF_VKEY);
        route.profile.solana.as_mut().unwrap().handoff_program_vkey = handoff_key.into();
        let mut proof = HandoffPublicValues {
            context: RecorderContext {
                recorder_program: [6; 32],
                slot: 1100,
                shred_version: 50093,
                slots_per_epoch: 100,
                warmup: false,
                epoch: 11,
                trusted_set_hash: [4; 32],
            },
            new_set_hash: [7; 32],
            new_total_stake: 900,
            listed_stake: 720,
            known_key_table_hash: [5; 32],
        };
        let encoded = proof.encode();
        let mut obsolete = encoded.clone();
        obsolete[7] = b'1';
        obsolete.drain(139..147);
        assert!(route.handoff_successor(&obsolete).is_err());
        route.client = route.handoff_successor(&encoded).unwrap();
        assert!(route.handoff_successor(&encoded).is_err());
        proof.listed_stake = 719;
        assert!(route.handoff_successor(&proof.encode()).is_err());
        proof.listed_stake = 850;
        proof.new_total_stake = 901;
        assert!(route.handoff_successor(&proof.encode()).is_err());
        proof.new_total_stake = 900;
        proof.context.trusted_set_hash = [7; 32];
        assert!(route.handoff_successor(&proof.encode()).is_err());
        proof.context.trusted_set_hash = [4; 32];
        proof.new_set_hash = [8; 32];
        route.client = route.handoff_successor(&proof.encode()).unwrap();
        assert_eq!(route.client.handoff.as_ref().unwrap().listed_stake, 850);
        proof.context.trusted_set_hash = [8; 32];
        proof.context.epoch = 12;
        proof.context.slot = 1200;
        proof.new_set_hash = [9; 32];
        route.client = route.handoff_successor(&proof.encode()).unwrap();
        assert_eq!(route.client.epoch, 12);
        assert!(route.handoff_successor(&encoded).is_err());

        let journal = guest::DepositPublicValues {
            validator_set_hash: [9; 32],
            total_stake: 900,
            fast_finality: true,
            block: guest::BlockPublicValues {
                slot: 1201,
                block_id: [1; 32],
                shred_version: 50093,
                state: guest::StatePublicValues {
                    bank_hash: [2; 32],
                    parent_bank_hash: [3; 32],
                    vault_program: [4; 32],
                    route_binding: [5; 32],
                    changed_accounts: 2,
                    receipts: vec![guest::Receipt {
                        address: [6; 32],
                        pftl_recipient: [7; 32],
                        amount: 42,
                        nonce: [8; 32],
                        depositor: [10; 32],
                        deposit_id: [11; 32],
                    }],
                },
            },
        };
        let decoded = SolanaDepositPublicValues::decode(&journal.encode()).unwrap();
        assert!(decoded.root_recipient_format);
        assert_eq!(decoded.validator_set_hash, "09".repeat(32));
        assert_eq!(decoded.total_stake, 900);
        assert_eq!(decoded.route_binding, "05".repeat(32));
        let receipt = &decoded.receipts[0];
        assert_eq!(receipt.slot, 1201);
        assert_eq!(receipt.program_id, "04".repeat(32));
        assert_eq!(receipt.recipient, format!("pf{}", "07".repeat(32)));
        assert!(postfiat_types::root_accounts::RootAddress::is_canonical(
            &receipt.recipient
        ));
        assert_eq!(receipt.amount_atoms, 42);
        assert_eq!(receipt.deposit_id, "0b".repeat(32));
    }

    fn build_v3_journal(
        route: &SolanaRouteState,
        recipient_bytes: [u8; 32],
        amount_atoms: u64,
        tip_slot: Option<u64>,
    ) -> Vec<u8> {
        let mut values = if tip_slot.is_some() {
            b"PFSOLDP4".to_vec()
        } else {
            b"PFSOLDP3".to_vec()
        };
        values.extend([4; 32]);
        values.extend(600u128.to_le_bytes());
        values.push(1);
        values.extend(1011u64.to_le_bytes());
        values.extend([3; 32]);
        values.extend(50093u16.to_le_bytes());
        values.extend([6; 64]);
        values.extend(hex_to_bytes(&route.profile.vault_address).unwrap());
        values.extend(hex_to_bytes(&route.profile.solana.as_ref().unwrap().route_binding).unwrap());
        values.extend(1u32.to_le_bytes());
        values.extend(1u32.to_le_bytes());
        values.extend([9; 32]);
        values.extend([10; 32]);
        values.extend(recipient_bytes);
        values.extend(amount_atoms.to_le_bytes());
        values.extend([12; 32]);
        values.extend([13; 32]);
        if let Some(tip) = tip_slot {
            values.extend(tip.to_le_bytes());
        }
        values
    }

    fn setup_root_genesis(
        recipient_bytes: [u8; 32],
    ) -> (Genesis, LedgerState, SolanaRouteState, Vec<u8>, String) {
        let mut genesis = Genesis::new("postfiat-root-local");
        genesis.root_account_hash = Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
        let issuer = format!("pf{}", "01".repeat(32));
        let family = AssetDefinition::new(&genesis.chain_id, &issuer, "pfUSDC", 1, 6).unwrap();
        let client = SolanaLightClient {
            epoch: 10,
            validator_set_hash: "04".repeat(32),
            total_stake: "600".into(),
            known_key_table_hash: "05".repeat(32),
            handoff: None,
        };
        let profile = VaultBridgeRouteProfileV1 {
            schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.into(),
            route_id: SOLANA_USDC_ROUTE.into(),
            asset_id: family.asset_id.clone(),
            source_chain_id: 0,
            vault_address: "07".repeat(32),
            token_address: "08".repeat(32),
            vault_runtime_code_hash: String::new(),
            token_runtime_code_hash: String::new(),
            route_epoch: 1,
            verifier_kind: SOLANA_DEPOSIT_PROOF.into(),
            verifier_program_vkey: format!("0x{}", "01".repeat(32)),
            verifier_policy_hash: String::new(),
            verifier_proof_encoding: postfiat_types::NAV_SP1_PROOF_ENCODING_GROTH16.into(),
            evidence_tier: postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.into(),
            min_attestations: 0,
            minimum_confirmations: 0,
            min_challenge_bond: 0,
            max_proof_bytes: 4096,
            max_public_values_bytes: 16384,
            max_snapshot_age_blocks: 100,
            challenge_window_blocks: 1,
            max_epoch_gap_blocks: 100,
            settle_deadline_blocks: 10,
            activation_height: 10,
            expires_at_height: 1000,
            solana: Some(SolanaRoutePins {
                safety: None,
                genesis_hash: "01".repeat(32),
                route_binding: postfiat_types::solana_deposit_route_binding(
                    &genesis.chain_id,
                    &genesis_hash(&genesis),
                    SOLANA_USDC_ROUTE,
                    &"01".repeat(32),
                    &"07".repeat(32),
                )
                .unwrap(),
                shred_version: 50093,
                handoff_program_vkey: format!("0x{}", "02".repeat(32)),
                slots_per_epoch: 100,
                epoch_warmup: false,
                recorder_program: "06".repeat(32),
                anchor_slot: 1010,
                anchor: client.clone(),
            }),
        };
        let route = SolanaRouteState {
            exclusions: Default::default(),
            profile,
            client,
            epoch_history: Default::default(),
        };
        let values = build_v3_journal(&route, recipient_bytes, 5_000_000, None);
        let recipient = format!("pf{}", bytes_to_hex(&recipient_bytes));
        assert!(postfiat_types::root_accounts::RootAddress::is_canonical(
            &recipient
        ));
        let mut ledger = LedgerState::new(vec![
            Account::new(issuer.clone(), 10_000_000_000, None),
            Account::new(recipient.clone(), 10_000_000_000, None),
        ]);
        ledger.nav_assets.push(
            NavTrackedAsset::new(
                &family.asset_id,
                &family.issuer,
                &family.issuer,
                "fixture-profile",
                "USDC_ATOMS",
                &family.issuer,
            )
            .unwrap(),
        );
        ledger.asset_definitions.push(family);
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        (genesis, ledger, route, values, recipient)
    }

    /// Synthetic public-values unit test (calls `credit_verified` directly, skipping SP1 Groth16
    /// verification): verifies v3 `PFSOLDP3`/`PFSOLDP4` credit on a root-account genesis and
    /// fail-closed rejection of legacy `PFSOLDP1`/`PFSOLDP2` magics (and vice versa on legacy
    /// rootless genesis).
    #[test]
    fn root_genesis_accepts_only_v3_magics_and_legacy_genesis_rejects_v3_magics() {
        let (genesis, mut ledger, mut route, values_v3, recipient) = setup_root_genesis([0xab; 32]);
        let (_, _, _, mut legacy_v1) = setup();
        legacy_v1[195..227].copy_from_slice(
            &hex_to_bytes(&route.profile.solana.as_ref().unwrap().route_binding).unwrap(),
        );
        let mut legacy_v2 = legacy_v1.clone();
        legacy_v2[..8].copy_from_slice(b"PFSOLDP2");
        legacy_v2.extend(1101u64.to_le_bytes());

        // Root-account genesis must refuse legacy v1/v2 20-byte magics fail-closed.
        let before = ledger.clone();
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &legacy_v1)
                .unwrap_err()
                .0,
            "invalid_solana_deposit_values"
        );
        assert_eq!(ledger, before);
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &legacy_v2)
                .unwrap_err()
                .0,
            "invalid_solana_deposit_values"
        );
        assert_eq!(ledger, before);

        // Root-account genesis credits v3 PFSOLDP3 to the 64-hex root address and rejects replay.
        credit(&genesis, &mut ledger, &route, &values_v3).unwrap();
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
        assert_eq!(ledger.trustlines.len(), 1);
        assert_eq!(ledger.trustlines[0].account, recipient);
        assert_eq!(ledger.trustlines[0].balance, 5_000_000);
        let before_replay = ledger.clone();
        assert_eq!(
            credit(&genesis, &mut ledger, &route, &values_v3)
                .unwrap_err()
                .0,
            "duplicate_solana_deposit"
        );
        assert_eq!(ledger, before_replay);

        // Root-account genesis credits v3 ancestry PFSOLDP4 when client epoch matches tip.
        let mut values_v4 = build_v3_journal(&route, [0xab; 32], 2_500_000, Some(1101));
        values_v4[235..267].fill(0x99); // distinct deposit_id
        route.client.epoch = 11;
        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        credit(&genesis, &mut ledger, &route, &values_v4).unwrap();
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
        assert_eq!(ledger.trustlines[0].balance, 7_500_000);

        // Legacy/rootless genesis must refuse v3 PFSOLDP3/PFSOLDP4 fail-closed.
        let (legacy_genesis, mut legacy_ledger, legacy_route, _) = setup();
        let legacy_v3 = build_v3_journal(&legacy_route, [0xab; 32], 5_000_000, None);
        let legacy_v4 = build_v3_journal(&legacy_route, [0xab; 32], 5_000_000, Some(1101));
        let before_legacy = legacy_ledger.clone();
        assert_eq!(
            credit(
                &legacy_genesis,
                &mut legacy_ledger,
                &legacy_route,
                &legacy_v3
            )
            .unwrap_err()
            .0,
            "invalid_solana_deposit_values"
        );
        assert_eq!(legacy_ledger, before_legacy);
        assert_eq!(
            credit(
                &legacy_genesis,
                &mut legacy_ledger,
                &legacy_route,
                &legacy_v4
            )
            .unwrap_err()
            .0,
            "invalid_solana_deposit_values"
        );
        assert_eq!(legacy_ledger, before_legacy);
    }

    /// Integration test for the Solana-series -> NAVCoin funding leg on a root-account genesis.
    ///
    /// Note on proof scope (anti-psyop wording): Step 1 (Solana deposit credit) uses synthetic
    /// `PFSOLDP3` public values via `credit_verified` (skipping SP1 Groth16 verification). Steps 2
    /// and 3 execute real signed ML-DSA-87 appointed everyday-key transactions (`vault_bridge_nav_subscription_allocate`
    /// with `consume_supply_owner = depositor` followed by `nav_mint_at_nav`) through
    /// `execute_asset_transaction`, proving the Solana source-series balance on a 64-hex root
    /// address funds a NAVCoin subscription with full supply/bucket reconciliation.
    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn solana_series_on_root_account_funds_navcoin_subscription_and_reconciles() {
        check_solana_navcoin_subscription(false);
    }

    #[cfg(feature = "new-devnet-accounts")]
    #[test]
    fn vault_bridge_proof_lock_allows_solana_navcoin_subscription_and_redemption_top_up() {
        check_solana_navcoin_subscription(true);
    }

    #[cfg(feature = "new-devnet-accounts")]
    fn check_solana_navcoin_subscription(proof_lock: bool) {
        use crate::tests::vault_bridge_proof_lock::{amendment, govern};
        use postfiat_crypto_provider::signature::{
            keygen_from_seed, root_key_from_seeds, sign as sig_sign,
        };
        use postfiat_types::root_accounts::{everyday_context, ChainHash, RootAddress, EVERYDAY};
        use postfiat_types::{
            AssetCreateOperation, NavAssetRegisterOperation, NavEpochFinalizeOperation,
            NavProfileRegisterOperation, NavReserveSubmitOperation, TrustSetOperation,
            UnsignedAssetTransaction, ADDRESS_NAMESPACE, ASSET_CREATE_TRANSACTION_KIND,
            NAV_ASSET_REGISTER_TRANSACTION_KIND, NAV_EPOCH_FINALIZE_TRANSACTION_KIND,
            NAV_PROFILE_REGISTER_TRANSACTION_KIND, NAV_PROFILE_VERIFIER_MULTI_FETCH,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND, TRUST_SET_TRANSACTION_KIND, VAULT_BRIDGE_UNIT,
        };

        let make_root_actor = |label: u8| {
            let mut root_seeds = [0u8; 96];
            root_seeds[..48].fill(label);
            let root_kp = root_key_from_seeds(&root_seeds);
            let address = RootAddress::derive(
                ChainHash::Sha3_384,
                root_kp.public_key.as_slice().try_into().unwrap(),
            );
            let everyday = keygen_from_seed(EVERYDAY, &[label.wrapping_add(100); 32]).unwrap();
            let mut account = Account::new(
                address.to_string(),
                10_000_000_000,
                Some(bytes_to_hex(&everyday.public_key)),
            );
            account.root_authority = Some(postfiat_types::RootAuthority {
                epochs: vec![postfiat_types::root_accounts::EverydayEpoch {
                    rotated_root: None,
                    epoch: 1,
                    everyday_scheme: EVERYDAY.algorithm_id().into(),
                    public_key_hex: bytes_to_hex(&everyday.public_key),
                    guard: false,
                    active_from_height: 0,
                    superseded_at_height: None,
                }],
                free_edit: false,
                protection_fees: 0,
                root_public_key_hex: bytes_to_hex(&root_kp.public_key),
                everyday_scheme: EVERYDAY.algorithm_id().into(),
                epoch: 1,
                root_sequence: None,
                spending: Default::default(),
            });
            (address, everyday, account)
        };

        let sign_everyday_asset_tx =
            |genesis: &Genesis,
             ledger: &LedgerState,
             from: &str,
             everyday: &postfiat_crypto_provider::signature::SignatureKeyPair,
             kind: &str,
             sequence: u64,
             operation: AssetTransactionOperation|
             -> SignedAssetTransaction {
                let mut fee = MIN_TRANSFER_FEE;
                for _ in 0..8 {
                    let unsigned = UnsignedAssetTransaction {
                        everyday_intent: None,
                        root_business: None,
                        chain_id: genesis.chain_id.clone(),
                        genesis_hash: genesis_hash(genesis),
                        protocol_version: genesis.protocol_version,
                        address_namespace: ADDRESS_NAMESPACE.to_string(),
                        transaction_kind: kind.to_string(),
                        signature_algorithm_id: EVERYDAY.algorithm_id().to_string(),
                        source: from.to_string(),
                        fee,
                        sequence,
                        operation: operation.clone(),
                    };
                    let signature = sig_sign(
                        EVERYDAY,
                        &everyday.private_key,
                        &everyday_context(1),
                        &unsigned.signing_bytes(),
                    )
                    .expect("sign everyday asset tx");
                    let tx = SignedAssetTransaction {
                        unsigned,
                        algorithm_id: EVERYDAY.algorithm_id().to_string(),
                        public_key_hex: bytes_to_hex(&everyday.public_key),
                        signature_hex: bytes_to_hex(&signature),
                    };
                    let minimum_fee = minimum_asset_transaction_fee_for_ledger(ledger, &tx);
                    if fee >= minimum_fee {
                        return tx;
                    }
                    fee = minimum_fee;
                }
                panic!("minimum asset transaction fee did not converge");
            };

        let (issuer_addr, issuer_day, issuer_account) = make_root_actor(1);
        let (depositor_addr, depositor_day, depositor_account) = make_root_actor(2);
        let issuer = issuer_addr.to_string();
        let depositor = depositor_addr.to_string();
        assert!(RootAddress::is_canonical(&issuer));
        assert!(RootAddress::is_canonical(&depositor));

        let mut genesis = Genesis::new("postfiat-root-sol-nav");
        genesis.root_account_hash = Some(ChainHash::Sha3_384);
        genesis.pfusdc_source_series_activation_height = Some(1);
        let compatibility = AssetExecutionCompatibility::strict()
            .with_pfusdc_source_series_activation_height(Some(1));

        let mut ledger = LedgerState::new(vec![issuer_account, depositor_account]);
        ledger.everyday_key_owners = Some(
            ledger
                .accounts
                .iter()
                .filter_map(|a| {
                    let key = hex_to_bytes(a.public_key_hex.as_ref()?).ok()?;
                    let binding = postfiat_types::root_accounts::KeyAppointment {
                        owner: a.address.clone(),
                        epoch: a.root_authority.as_ref()?.epoch,
                    };
                    Some((
                        postfiat_types::root_accounts::everyday_key_fingerprint(&key),
                        binding,
                    ))
                })
                .collect(),
        );

        // Create pfUSDC family asset and register its NAVCoin target asset via signed root transactions.
        let create_pfusdc = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            ASSET_CREATE_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: issuer.clone(),
                code: "PFUSDC".to_string(),
                version: 1,
                precision: 6,
                display_name: "pfUSDC".to_string(),
                max_supply: Some(100_000_000),
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &create_pfusdc, 1).accepted);
        let pfusdc = ledger.asset_definitions[0].clone();

        let client = SolanaLightClient {
            epoch: 10,
            validator_set_hash: "04".repeat(32),
            total_stake: "600".into(),
            known_key_table_hash: "05".repeat(32),
            handoff: None,
        };
        let profile = VaultBridgeRouteProfileV1 {
            schema: postfiat_types::VAULT_BRIDGE_ROUTE_PROFILE_SCHEMA_V1.into(),
            route_id: SOLANA_USDC_ROUTE.into(),
            asset_id: pfusdc.asset_id.clone(),
            source_chain_id: 0,
            vault_address: "07".repeat(32),
            token_address: "08".repeat(32),
            vault_runtime_code_hash: String::new(),
            token_runtime_code_hash: String::new(),
            route_epoch: 1,
            verifier_kind: SOLANA_DEPOSIT_PROOF.into(),
            verifier_program_vkey: format!("0x{}", "01".repeat(32)),
            verifier_policy_hash: String::new(),
            verifier_proof_encoding: postfiat_types::NAV_SP1_PROOF_ENCODING_GROTH16.into(),
            evidence_tier: postfiat_types::VAULT_BRIDGE_EVIDENCE_TIER_RECEIPT_PROVEN.into(),
            min_attestations: 0,
            minimum_confirmations: 0,
            min_challenge_bond: 0,
            max_proof_bytes: 4096,
            max_public_values_bytes: 16384,
            max_snapshot_age_blocks: 100,
            challenge_window_blocks: 1,
            max_epoch_gap_blocks: 100,
            settle_deadline_blocks: 10,
            activation_height: 10,
            expires_at_height: 1000,
            solana: Some(SolanaRoutePins {
                safety: None,
                genesis_hash: "01".repeat(32),
                route_binding: postfiat_types::solana_deposit_route_binding(
                    &genesis.chain_id,
                    &genesis_hash(&genesis),
                    SOLANA_USDC_ROUTE,
                    &"01".repeat(32),
                    &"07".repeat(32),
                )
                .unwrap(),
                shred_version: 50093,
                handoff_program_vkey: format!("0x{}", "02".repeat(32)),
                slots_per_epoch: 100,
                epoch_warmup: false,
                recorder_program: "06".repeat(32),
                anchor_slot: 1010,
                anchor: client.clone(),
            }),
        };
        let route = SolanaRouteState {
            exclusions: Default::default(),
            profile: profile.clone(),
            client,
            epoch_history: Default::default(),
        };

        // Register a vault_bridge NAV proof profile binding pfUSDC to the Solana route's source_domain and policy_hash.
        let profile_register = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_PROFILE_REGISTER_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::NavProfileRegister(NavProfileRegisterOperation {
                registrant: issuer.clone(),
                verifier_kind: NAV_PROFILE_VERIFIER_MULTI_FETCH.to_string(),
                source_class: format!("vault_bridge:{}", profile.source_domain()),
                max_snapshot_age_blocks: 100,
                challenge_window_blocks: 0,
                max_epoch_gap_blocks: 100,
                settle_deadline_blocks: 0,
                min_challenge_bond: 0,
                min_attestations: 1,
                tolerance_bp: 0,
                bridge_observer_min_confirmations: 6,
                valuation_policy_hash: profile.profile_hash().unwrap(),
                vault_bridge_route_policy_hash: String::new(),
                sp1_program_vkey: String::new(),
                sp1_proof_encoding: String::new(),
                max_proof_bytes: 0,
                max_public_values_bytes: 0,
                public_values_schema: String::new(),
                source_manifest_hash: String::new(),
                valuation_unit_id: String::new(),
                max_observation_span_blocks: 0,
                allow_controlled_sources: false,
            }),
        );
        let reg_prof_receipt =
            execute_asset_transaction(&genesis, &mut ledger, &profile_register, 2);
        assert!(
            reg_prof_receipt.accepted,
            "profile register failed: {reg_prof_receipt:?}"
        );
        let vb_profile_id = ledger.nav_proof_profiles[0].profile_id.clone();

        let register_pfusdc = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_ASSET_REGISTER_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                issuer: issuer.clone(),
                asset_id: pfusdc.asset_id.clone(),
                reserve_operator: issuer.clone(),
                proof_profile: vb_profile_id,
                valuation_unit: "SOURCE_UNIT".to_string(),
                redemption_account: issuer.clone(),
            }),
        );
        let reg_pfusdc_receipt =
            execute_asset_transaction(&genesis, &mut ledger, &register_pfusdc, 3);
        assert!(
            reg_pfusdc_receipt.accepted,
            "register_pfusdc failed: {reg_pfusdc_receipt:?}"
        );

        let create_nav = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            ASSET_CREATE_TRANSACTION_KIND,
            4,
            AssetTransactionOperation::AssetCreate(AssetCreateOperation {
                issuer: issuer.clone(),
                code: "PFNAV".to_string(),
                version: 1,
                precision: 6,
                display_name: "pfNAV".to_string(),
                max_supply: Some(100_000_000),
                requires_authorization: false,
                freeze_enabled: true,
                clawback_enabled: false,
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &create_nav, 4).accepted);
        let navcoin = ledger.asset_definitions[1].clone();

        let register_nav = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_ASSET_REGISTER_TRANSACTION_KIND,
            5,
            AssetTransactionOperation::NavAssetRegister(NavAssetRegisterOperation {
                issuer: issuer.clone(),
                asset_id: navcoin.asset_id.clone(),
                reserve_operator: issuer.clone(),
                proof_profile: "nav-subscription-v0".to_string(),
                valuation_unit: "NAV_UNIT".to_string(),
                redemption_account: issuer.clone(),
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &register_nav, 5).accepted);

        let reserve_packet_hash = "bb".repeat(48);
        let reserve_submit = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_RESERVE_SUBMIT_TRANSACTION_KIND,
            6,
            AssetTransactionOperation::NavReserveSubmit(NavReserveSubmitOperation {
                source_provenance: Vec::new(),
                issuer: issuer.clone(),
                submitter: issuer.clone(),
                asset_id: navcoin.asset_id.clone(),
                epoch: 1,
                nav_per_unit: VAULT_BRIDGE_UNIT,
                circulating_supply: 100_000_000,
                verified_net_assets: 100_000_000,
                proof_profile: "nav-subscription-v0".to_string(),
                source_root: "01".repeat(48),
                attestor_root: "02".repeat(48),
                reserve_packet_hash: reserve_packet_hash.clone(),
                reserve_accounts: Vec::new(),
                sp1_proof_bytes: Vec::new(),
                sp1_public_values: Vec::new(),
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &reserve_submit, 6).accepted);

        let reserve_finalize = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_EPOCH_FINALIZE_TRANSACTION_KIND,
            7,
            AssetTransactionOperation::NavEpochFinalize(NavEpochFinalizeOperation {
                issuer: issuer.clone(),
                asset_id: navcoin.asset_id.clone(),
                epoch: 1,
                reserve_packet_hash: reserve_packet_hash.clone(),
            }),
        );
        assert!(execute_asset_transaction(&genesis, &mut ledger, &reserve_finalize, 7).accepted);

        ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));

        // Step 1 (synthetic public values, skipping Groth16): credit Solana-series trustline to depositor's 64-hex root account.
        let deposit_atoms = 5_000_000u64;
        let journal = build_v3_journal(&route, depositor_addr.0, deposit_atoms, None);
        credit(&genesis, &mut ledger, &route, &journal).unwrap();
        ledger.validate_asset_state(&genesis.chain_id).unwrap();

        let bucket_id = ledger.vault_bridge_bucket_states[0].bucket_id.clone();
        let receipt_id = ledger.vault_bridge_receipts[0].receipt_id.clone();
        let supply_allocation_id = ledger.vault_bridge_allocations[0].allocation_id.clone();
        let solana_series_id = postfiat_types::solana_source_series_id(
            &genesis.chain_id,
            &pfusdc.asset_id,
            &bucket_id,
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&depositor, &solana_series_id)
                .expect("depositor Solana-series trustline")
                .balance,
            deposit_atoms
        );

        // Depositor opens trustline for the target NAVCoin.
        let open_nav_line = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &depositor,
            &depositor_day,
            TRUST_SET_TRANSACTION_KIND,
            1,
            AssetTransactionOperation::TrustSet(TrustSetOperation {
                account: depositor.clone(),
                issuer: issuer.clone(),
                asset_id: navcoin.asset_id.clone(),
                limit: 100_000_000,
                authorized: false,
                frozen: false,
                reserve_paid: TRUSTLINE_STATE_EXPANSION_FEE,
            }),
        );
        let open_receipt = execute_asset_transaction(&genesis, &mut ledger, &open_nav_line, 11);
        assert!(
            open_receipt.accepted,
            "open NAV line failed: {open_receipt:?}"
        );

        // Step 2: Depositor (source = depositor's root account) funds NAVCoin subscription by
        // debiting their Solana-series trustline balance.
        let mut governance = postfiat_types::GovernanceState::new(1);
        let compatibility = if proof_lock {
            use postfiat_types::{
                GOVERNANCE_KIND_VAULT_BRIDGE_PROOF_LOCK_V1_ACTIVATION_HEIGHT as LOCK,
                GOVERNANCE_KIND_VAULT_BRIDGE_ROUTE_AUTHORITY_ACTIVATION_HEIGHT as AUTHORITY,
            };
            governance
                .amendments
                .extend([amendment(AUTHORITY, 10), amendment(LOCK, 12)]);
            govern(&mut governance, profile);
            compatibility.with_governance_bindings(&governance)
        } else {
            compatibility
        };
        assert_eq!(
            compatibility.vault_bridge_proof_lock_v1_active(12),
            proof_lock
        );
        let subscribe_atoms = 3_000_000u64;
        let allocate_tx = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &depositor,
            &depositor_day,
            VAULT_BRIDGE_NAV_SUBSCRIPTION_ALLOCATE_TRANSACTION_KIND,
            2,
            AssetTransactionOperation::VaultBridgeNavSubscriptionAllocate(
                VaultBridgeNavSubscriptionAllocateOperation {
                    operator: issuer.clone(),
                    nav_asset_id: navcoin.asset_id.clone(),
                    settlement_asset_id: pfusdc.asset_id.clone(),
                    settlement_bucket_id: bucket_id.clone(),
                    settlement_receipt_id: receipt_id,
                    settlement_amount_atoms: subscribe_atoms,
                    consume_supply_owner: Some(depositor.clone()),
                    consume_supply_allocation_id: Some(supply_allocation_id),
                    nav_recipient: Some(depositor.clone()),
                    subscription_id: Some("sol-root-nav-sub-1".to_string()),
                },
            ),
        );
        let allocate_receipt = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &allocate_tx,
            12,
            compatibility,
        );
        assert!(
            allocate_receipt.accepted,
            "Solana-series NAV subscription allocate failed: {allocate_receipt:?}"
        );
        assert_eq!(
            ledger
                .trustline_for_account_asset(&depositor, &solana_series_id)
                .unwrap()
                .balance,
            deposit_atoms - subscribe_atoms,
            "depositor Solana-series trustline must be debited by subscription amount"
        );
        let sub_allocation_id = ledger
            .vault_bridge_allocations
            .iter()
            .find(|a| a.purpose == VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION)
            .expect("NAV subscription allocation")
            .allocation_id
            .clone();

        // Step 3: Mint NAVCoin to the same depositor root account backed by that Solana subscription allocation.
        let mint_tx = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_MINT_AT_NAV_TRANSACTION_KIND,
            8,
            AssetTransactionOperation::NavMintAtNav(NavMintAtNavOperation {
                issuer: issuer.clone(),
                to: depositor.clone(),
                asset_id: navcoin.asset_id.clone(),
                amount: subscribe_atoms,
                epoch: 1,
                reserve_packet_hash: reserve_packet_hash.clone(),
                settlement_asset_id: pfusdc.asset_id.clone(),
                settlement_bucket_id: bucket_id.clone(),
                settlement_allocation_id: sub_allocation_id.clone(),
                settlement_amount_atoms: subscribe_atoms,
            }),
        );
        let mint_receipt = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &mint_tx,
            13,
            compatibility,
        );
        assert!(mint_receipt.accepted, "NAV mint failed: {mint_receipt:?}");
        assert_eq!(
            ledger
                .trustline_for_account_asset(&depositor, &navcoin.asset_id)
                .unwrap()
                .balance,
            subscribe_atoms,
            "depositor root account must receive NAVCoin credit"
        );

        // Step 4: Full supply-versus-bucket reconciliation passes.
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
        let bucket = ledger.vault_bridge_bucket(&bucket_id).unwrap();
        assert_eq!(bucket.counted_value_atoms, deposit_atoms);
        assert_eq!(
            bucket.outstanding_vault_bridge_atoms,
            deposit_atoms - subscribe_atoms
        );
        assert_eq!(bucket.nav_subscription_allocations_atoms, subscribe_atoms);

        if !proof_lock {
            return;
        }

        // Solana credit allocates the entire receipt. Model one atom of free
        // backing so settling the full subscription must use a receipt top-up.
        let index = ledger
            .vault_bridge_allocation_position(&sub_allocation_id)
            .unwrap();
        ledger.vault_bridge_allocations[index].released_atoms = 1;
        ledger.vault_bridge_bucket_states[0].nav_subscription_allocations_atoms -= 1;
        ledger.vault_bridge_receipts[0].allocated_value_atoms -= 1;
        ledger.validate_asset_state(&genesis.chain_id).unwrap();

        let redeem = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &depositor,
            &depositor_day,
            NAV_REDEEM_AT_NAV_TRANSACTION_KIND,
            3,
            AssetTransactionOperation::NavRedeemAtNav(postfiat_types::NavRedeemAtNavOperation {
                owner: depositor.clone(),
                issuer: issuer.clone(),
                asset_id: navcoin.asset_id.clone(),
                amount: subscribe_atoms,
                epoch: 1,
                reserve_packet_hash,
            }),
        );
        let result = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &redeem,
            14,
            compatibility,
        );
        assert!(result.accepted, "{result:?}");
        let settle = sign_everyday_asset_tx(
            &genesis,
            &ledger,
            &issuer,
            &issuer_day,
            NAV_REDEEM_SETTLE_TRANSACTION_KIND,
            9,
            AssetTransactionOperation::NavRedeemSettle(NavRedeemSettleOperation {
                issuer: issuer.clone(),
                asset_id: navcoin.asset_id,
                redemption_id: ledger.nav_redemptions[0].redemption_id.clone(),
                settlement_receipt_hash: "0c".repeat(48),
                settlement_asset_id: pfusdc.asset_id,
                settlement_bucket_id: bucket_id.clone(),
                settlement_allocation_id: sub_allocation_id,
                settlement_amount_atoms: subscribe_atoms,
            }),
        );
        let result = execute_asset_transaction_with_compatibility(
            &genesis,
            &mut ledger,
            &settle,
            15,
            compatibility,
        );
        assert!(result.accepted, "{result:?}");
        let top_up = ledger
            .vault_bridge_allocations
            .iter()
            .find(|a| a.purpose == VAULT_BRIDGE_ALLOCATION_PURPOSE_REDEMPTION)
            .expect("Solana receipt must cover the shortfall");
        assert_eq!(
            top_up.receipt_id,
            ledger.vault_bridge_receipts[0].receipt_id
        );
        assert_eq!(top_up.amount_atoms, 1);
        let bucket = ledger.vault_bridge_bucket(&bucket_id).unwrap();
        assert_eq!(bucket.outstanding_vault_bridge_atoms, deposit_atoms);
        assert_eq!(bucket.nav_subscription_allocations_atoms, 0);
        ledger.validate_asset_state(&genesis.chain_id).unwrap();
    }

    #[test]
    fn solana_epoch_history_bounds_v1_rejects_stale_deposits_and_preserves_pre_activation_replay() {
        let (genesis, mut ledger, mut route, base_values) = setup();
        let anchor = route.client.clone(); // epoch 10, slots_per_epoch = 100
        let anchor_epoch = anchor.epoch;
        route.epoch_history.insert(anchor_epoch, anchor.clone());

        // Advance route client to epoch 30 (lag from anchor 10 is 20 > MAX_EPOCH_LAG=16).
        let tip_epoch = anchor_epoch + postfiat_types::MAX_EPOCH_LAG + 4; // 30
        let boundary_epoch = tip_epoch - postfiat_types::MAX_EPOCH_LAG; // 14 (exact lag = 16)
        let stale_epoch = boundary_epoch - 1; // 13 (lag = 17 > 16)
        for epoch in (anchor_epoch + 1)..=tip_epoch {
            let prev = route.client.clone();
            route.epoch_history.insert(prev.epoch, prev);
            route.client = SolanaLightClient {
                epoch,
                validator_set_hash: format!("{:064x}", epoch),
                total_stake: "600".into(),
                known_key_table_hash: anchor.known_key_table_hash.clone(),
                handoff: None,
            };
        }

        let build_deposit_for_epoch =
            |epoch: u64, fast_finality: u8, deposit_byte: u8| -> Vec<u8> {
                let mut v = base_values.clone();
                let set_hash = if epoch == anchor_epoch {
                    hex_to_bytes(&anchor.validator_set_hash).unwrap()
                } else {
                    hex_to_bytes(&format!("{:064x}", epoch)).unwrap()
                };
                v[8..40].copy_from_slice(&set_hash);
                v[56] = fast_finality;
                let slot = epoch * 100 + 11;
                v[57..65].copy_from_slice(&slot.to_le_bytes());
                // Unique deposit_id at offset 235..267.
                v[235..267].fill(deposit_byte);
                v
            };

        // Verify fast_finality flag decoding for both 0 and 1.
        let slow_deposit = build_deposit_for_epoch(anchor_epoch, 0, 0x21);
        let fast_deposit = build_deposit_for_epoch(boundary_epoch, 1, 0x22);
        assert!(
            !SolanaDepositPublicValues::decode(&slow_deposit)
                .unwrap()
                .fast_finality
        );
        assert!(
            SolanaDepositPublicValues::decode(&fast_deposit)
                .unwrap()
                .fast_finality
        );

        // Pre-activation (activation height unset, or height < activation): stale anchor-epoch
        // deposit (lag = 20 > MAX_EPOCH_LAG) still succeeds for byte-identical legacy replay.
        let hash = route.profile.profile_hash().unwrap();
        let pre_compat = AssetExecutionCompatibility::strict()
            .with_solana_epoch_history_bounds_v1_activation_height(Some(20));
        let mut pre_ledger = ledger.clone();
        pre_ledger.solana_route = postfiat_types::ledger_option(Some(route.clone()));
        credit_verified(
            &genesis,
            &mut pre_ledger,
            &route,
            &hash,
            &slow_deposit,
            19,
            pre_compat,
            &[],
            &mut Vec::new(),
        )
        .expect("pre-activation stale-epoch deposit must replay unchanged");

        // Post-activation (height >= activation): prune epoch_history and enforce MAX_EPOCH_LAG.
        let mut pruned_route = route.clone();
        pruned_route.prune_epoch_history();
        assert_eq!(
            pruned_route.epoch_history.len(),
            postfiat_types::MAX_EPOCH_LAG as usize + 1
        );
        assert_eq!(
            pruned_route.epoch_history.get(&anchor_epoch),
            Some(&anchor),
            "anchor retained in map to preserve validate_asset_state invariant"
        );
        assert!(!pruned_route.epoch_history.contains_key(&stale_epoch));
        assert!(pruned_route.epoch_history.contains_key(&boundary_epoch));

        ledger.solana_route = postfiat_types::ledger_option(Some(pruned_route.clone()));
        ledger
            .validate_asset_state(&genesis.chain_id)
            .expect("validate_asset_state must pass after epoch_history pruning");

        let post_compat = AssetExecutionCompatibility::strict()
            .with_solana_epoch_history_bounds_v1_activation_height(Some(20));

        // 1) Deposit targeting retained anchor epoch (lag = 20 > MAX_EPOCH_LAG) MUST be rejected!
        let anchor_stale_err = credit_verified(
            &genesis,
            &mut ledger,
            &pruned_route,
            &hash,
            &slow_deposit,
            20,
            post_compat,
            &[],
            &mut Vec::new(),
        )
        .unwrap_err();
        assert_eq!(anchor_stale_err.0, "solana_certificate_epoch_stale");

        // 2) Deposit targeting stale_epoch = tip - MAX_EPOCH_LAG - 1 MUST be rejected (even on unpruned map)!
        let stale_deposit = build_deposit_for_epoch(stale_epoch, 1, 0x23);
        let stale_err = credit_verified(
            &genesis,
            &mut ledger,
            &route,
            &hash,
            &stale_deposit,
            20,
            post_compat,
            &[],
            &mut Vec::new(),
        )
        .unwrap_err();
        assert_eq!(stale_err.0, "solana_certificate_epoch_stale");

        // 3) Deposit at exact boundary epoch = tip - MAX_EPOCH_LAG MUST succeed!
        credit_verified(
            &genesis,
            &mut ledger,
            &pruned_route,
            &hash,
            &fast_deposit,
            20,
            post_compat,
            &[],
            &mut Vec::new(),
        )
        .expect("deposit at exact MAX_EPOCH_LAG boundary must be accepted");

        // 4) Genesis-level activation (`Genesis::for_new_chain` -> Some(1)) also enforces without
        //    requiring a separate governance amendment on compatibility.
        let mut new_genesis = Genesis::for_new_chain(&genesis.chain_id, 1);
        new_genesis.solana_epoch_history_bounds_v1_activation_height = Some(1);
        let genesis_err = credit_verified(
            &new_genesis,
            &mut ledger,
            &pruned_route,
            &hash,
            &slow_deposit,
            10,
            AssetExecutionCompatibility::strict(),
            &[],
            &mut Vec::new(),
        )
        .unwrap_err();
        assert_eq!(genesis_err.0, "solana_certificate_epoch_stale");
    }
}
