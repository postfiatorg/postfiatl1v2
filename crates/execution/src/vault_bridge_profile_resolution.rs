/// True when a proof_profile string is shaped like a registered profile id
/// (96 lowercase hex chars) rather than a legacy free-text label.
fn is_nav_profile_id_shaped(value: &str) -> bool {
    value.len() == NAV_PROFILE_ID_HEX_LEN
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

/// Resolve the registered proof profile governing a NAV asset, if any.
/// Legacy assets whose proof_profile is a free-text label resolve to None
/// and keep pre-profile semantics.
fn nav_profile_for_asset<'a>(
    ledger: &'a LedgerState,
    nav_asset: &NavTrackedAsset,
) -> Option<&'a NavProofProfile> {
    if !is_nav_profile_id_shaped(&nav_asset.proof_profile) {
        return None;
    }
    ledger.nav_proof_profile(&nav_asset.proof_profile)
}

fn vault_bridge_profile_for_asset<'a>(
    ledger: &'a LedgerState,
    nav_asset: &NavTrackedAsset,
) -> Result<&'a NavProofProfile, (&'static str, String)> {
    let profile = nav_profile_for_asset(ledger, nav_asset).ok_or_else(|| {
        (
            "missing_vault_bridge_profile",
            "vault bridge asset requires a registered NAV proof profile".to_string(),
        )
    })?;
    if !profile
        .source_class
        .starts_with(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
    {
        return Err((
            "nav_profile_not_vault_bridge",
            "vault bridge asset operation requires a vault_bridge:<source_domain> NAV proof profile"
                .to_string(),
        ));
    }
    let source_domain = profile
        .source_class
        .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
        .unwrap_or_default();
    if source_domain.is_empty() {
        return Err((
            "bad_vault_bridge_profile",
            "vault bridge asset profile source_class must include a nonempty source domain"
                .to_string(),
        ));
    }
    if vault_bridge_route_policy_hash(profile).is_empty() {
        return Err((
            "bad_vault_bridge_profile",
            "vault bridge asset profile route policy hash must be nonempty".to_string(),
        ));
    }
    Ok(profile)
}

fn vault_bridge_route_policy_hash(profile: &NavProofProfile) -> &str {
    if profile.vault_bridge_route_policy_hash.is_empty() {
        &profile.valuation_policy_hash
    } else {
        &profile.vault_bridge_route_policy_hash
    }
}

fn vault_bridge_proof_verifier(kind: &str) -> bool {
    matches!(
        kind,
        NAV_PROFILE_VERIFIER_SP1_GROTH16
            | NAV_PROFILE_VERIFIER_SP1_ARBITRUM_FINALITY_V1
            | NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1
            | NAV_PROFILE_VERIFIER_SP1_ARC_FINALITY_V1
    )
}

/// Shared by route activation and NAV registration. Matching the policy hash
/// alone is insufficient: a registrant supplies that field independently.
pub fn validate_route_nav_profile(
    route: &postfiat_types::VaultBridgeRouteProfileV1,
    route_hash: &str,
    profile: &postfiat_types::NavProofProfile,
) -> Result<(), String> {
    let expected_source_class = format!("vault_bridge:{}", route.source_domain());
    let verifier_contract_matches = if vault_bridge_proof_verifier(&route.verifier_kind) {
        profile.valuation_policy_hash == route.verifier_policy_hash
            && profile.sp1_program_vkey == route.verifier_program_vkey
            && profile.sp1_proof_encoding == route.verifier_proof_encoding
            && profile.max_proof_bytes == route.max_proof_bytes
            && profile.max_public_values_bytes == route.max_public_values_bytes
    } else {
        profile.valuation_policy_hash == route_hash
            && profile.sp1_program_vkey.is_empty()
            && profile.sp1_proof_encoding.is_empty()
            && profile.max_proof_bytes == 0
            && profile.max_public_values_bytes == 0
    };
    if profile.source_class != expected_source_class
        || vault_bridge_route_policy_hash(profile) != route_hash
        || profile.verifier_kind != route.verifier_kind
        || profile.max_snapshot_age_blocks != route.max_snapshot_age_blocks
        || profile.challenge_window_blocks != route.challenge_window_blocks
        || profile.max_epoch_gap_blocks != route.max_epoch_gap_blocks
        || profile.settle_deadline_blocks != route.settle_deadline_blocks
        || profile.min_challenge_bond != route.min_challenge_bond
        || profile.min_attestations != route.min_attestations
        || profile.bridge_observer_min_confirmations != route.minimum_confirmations
        || !verifier_contract_matches
    {
        return Err(
            "vault bridge route does not exactly match the active NAV proof profile".to_string(),
        );
    }
    Ok(())
}

fn ensure_vault_bridge_registration(
    ledger: &LedgerState,
    operation: &postfiat_types::NavAssetRegisterOperation,
    candidate: Option<&NavProofProfile>,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let existing = ledger.nav_asset(&operation.asset_id);
    let protected = existing
        .and_then(|asset| nav_profile_for_asset(ledger, asset))
        .is_some_and(|p| {
            p.source_class
                .starts_with(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
                && vault_bridge_proof_verifier(&p.verifier_kind)
        });
    // Expiry or a later rotation must never restore issuer discretion.
    // Solana routes carry their own signed pins independent of the EVM NAV
    // proof profile (matching GovernanceState::active_vault_bridge_route_profile).
    let routes = rules
        .bridge_governance
        .filter(|g| {
            g.vault_bridge_route_authority_activation_height()
                .is_some_and(|h| height >= h)
        })
        .into_iter()
        .flat_map(|g| {
            let exit_hash = postfiat_types::solana_exit::registered(g)
                .map(|(exit, _)| exit.profile_hash.as_str());
            g.vault_bridge_route_profiles.iter().filter(move |r| {
                r.profile.solana.is_none()
                    && r.profile.asset_id == operation.asset_id
                    && !(matches!(
                        r.profile_hash.as_str(),
                        postfiat_types::solana_exit::PROFILE_HASH
                            | postfiat_types::solana_exit::TESTNET_PROFILE_HASH
                    ) && exit_hash == Some(r.profile_hash.as_str()))
            })
        });
    let governed = routes.clone().next().is_some();
    if !protected && !governed {
        return Ok(());
    }
    let profile = candidate
        .filter(|p| {
            vault_bridge_proof_verifier(&p.verifier_kind)
                && (!governed || !p.vault_bridge_route_policy_hash.is_empty())
                && p.source_class
                    .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
                    .is_some_and(|domain| !domain.is_empty())
                && (p.registered_by == operation.issuer
                    || p.registered_by == operation.reserve_operator)
        })
        .ok_or_else(|| {
            (
                "vault_bridge_proof_required",
                "expected an issuer or reserve operator vault bridge proof profile".into(),
            )
        })?;

    if let Some(old) = existing.filter(|a| {
        a.reserve_operator != a.issuer && a.reserve_operator != operation.reserve_operator
    }) {
        ensure_operator_not_pinned(ledger, old, height)?;
    }

    // Governance checks the NAV binding *before* committing the next route.
    // A fresh hash may be staged, but it cannot authorize ingress. Reusing a
    // committed hash must preserve its entire verifier contract.
    for route in routes {
        if vault_bridge_route_policy_hash(profile) == route.profile_hash {
            validate_route_nav_profile(&route.profile, &route.profile_hash, profile)
                .map_err(|error| ("vault_bridge_route_authority_mismatch", error))?;
        }
    }
    Ok(())
}

/// The pinned resolver admits profiles registered by the issuer or *current*
/// operator. Dropping the operator could leave only an observer sibling for a
/// live source and policy. Buckets cover burns and outstanding redemptions.
fn ensure_operator_not_pinned(
    ledger: &LedgerState,
    old: &NavTrackedAsset,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let active = nav_profile_for_asset(ledger, old);
    let lost: std::collections::BTreeSet<_> = ledger
        .nav_proof_profiles
        .iter()
        .filter(|p| p.registered_by == old.reserve_operator)
        .filter_map(|p| {
            let domain = p
                .source_class
                .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)?;
            let policy = vault_bridge_route_policy_hash(p);
            // An operator cannot pin itself by registering an unused sibling
            // of the selected issuer profile.
            if active.is_some_and(|a| {
                a.registered_by == old.issuer
                    && a.source_class == p.source_class
                    && vault_bridge_route_policy_hash(a) == policy
            }) {
                return None;
            }
            Some((domain, policy))
        })
        .collect();
    if lost.is_empty() {
        return Ok(());
    }
    // Finalized deposits remain claimable past expires_at_height and still
    // resolve their pinned policy; cancelled deposits cannot advance further.
    if ledger.vault_bridge_deposits.iter().any(|d| {
        d.asset_id == old.asset_id
            && (d.status == postfiat_types::VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED
                || (d.status != postfiat_types::VAULT_BRIDGE_DEPOSIT_STATUS_CANCELLED
                    && d.expires_at_height >= height))
            && lost.contains(&(d.evidence.source_domain().as_str(), d.policy_hash.as_str()))
    }) || ledger.vault_bridge_receipts.iter().any(|r| {
        r.asset_id == old.asset_id
            && r.expires_at_height >= height
            && lost.contains(&(r.source_domain.as_str(), r.policy_hash.as_str()))
    }) || ledger.vault_bridge_bucket_states.iter().any(|b| {
        b.asset_id == old.asset_id
            && lost.contains(&(b.source_domain.as_str(), b.policy_hash.as_str()))
    }) {
        return Err((
            "vault_bridge_operator_pinned",
            "reserve operator is still needed to resolve a pinned bridge policy".into(),
        ));
    }
    Ok(())
}

/// A staged rotation, or a mismatched binding inherited at activation, cannot
/// authorize new ingress. Existing lifecycle operations use their pinned policy.
fn ensure_vault_bridge_ingress_profile(
    ledger: &LedgerState,
    asset_id: &str,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let Some(governance) = rules.bridge_governance else {
        return Ok(());
    };
    if !rules.vault_bridge_proof_lock_v1_active(height)
        || governance
            .vault_bridge_route_authority_activation_height()
            .is_none_or(|h| height < h)
    {
        return Ok(());
    }
    let mismatch = |error| ("vault_bridge_route_authority_mismatch", error);
    let route = governance
        .active_vault_bridge_route_profile(asset_id, height)
        .map_err(mismatch)?;
    let profile = ledger
        .nav_asset(asset_id)
        .and_then(|asset| nav_profile_for_asset(ledger, asset))
        .ok_or_else(|| mismatch("missing governed NAV proof profile".into()))?;
    validate_route_nav_profile(&route.profile, &route.profile_hash, profile).map_err(mismatch)
}

/// Resolve an immutable historical vault-bridge policy pinned by an existing
/// deposit, receipt, bucket, or redemption. New ingress still resolves through
/// `vault_bridge_profile_for_asset`; this resolver exists only so an in-flight
/// lifecycle can finish safely after the asset's active route rotates.
fn vault_bridge_profile_for_pinned_policy<'a>(
    ledger: &'a LedgerState,
    nav_asset: &NavTrackedAsset,
    source_domain: &str,
    policy_hash: &str,
) -> Result<&'a NavProofProfile, (&'static str, String)> {
    ensure_vault_bridge_asset_registration(ledger, nav_asset)?;
    let expected_source_class =
        format!("{VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX}{source_domain}");
    let matches: Vec<&NavProofProfile> = ledger
        .nav_proof_profiles
        .iter()
        .filter(|profile| {
            profile.source_class == expected_source_class
                && vault_bridge_route_policy_hash(profile) == policy_hash
                && (profile.registered_by == nav_asset.issuer
                    || profile.registered_by == nav_asset.reserve_operator)
        })
        .collect();
    let profile = match matches.as_slice() {
        [] => {
            return Err((
                "missing_vault_bridge_pinned_profile",
                "vault bridge lifecycle references a source/policy profile that is not registered"
                    .to_string(),
            ));
        }
        [single] => *single,
        many => {
            // Several sibling profiles can legitimately share one source domain
            // and route policy (for example a verifier-kind rotation). The
            // asset's currently pinned proof profile is the unambiguous choice;
            // only when the asset points elsewhere is the set truly ambiguous.
            match many
                .iter()
                .find(|profile| profile.profile_id == nav_asset.proof_profile)
            {
                Some(pinned) => *pinned,
                None => {
                    return Err((
                        "ambiguous_vault_bridge_pinned_profile",
                        "vault bridge lifecycle source/policy profile resolves ambiguously"
                            .to_string(),
                    ));
                }
            }
        }
    };
    ensure_vault_bridge_source_policy(profile, source_domain, policy_hash)?;
    Ok(profile)
}

fn ensure_vault_bridge_source_policy(
    profile: &NavProofProfile,
    source_domain: &str,
    policy_hash: &str,
) -> Result<(), (&'static str, String)> {
    let Some(profile_source_domain) = profile
        .source_class
        .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
    else {
        return Err((
            "nav_profile_not_vault_bridge",
            "vault bridge asset operation requires a vault_bridge:<source_domain> profile"
                .to_string(),
        ));
    };
    if profile_source_domain != source_domain {
        return Err((
            "vault_bridge_source_domain_mismatch",
            "vault bridge asset source_domain must match the NAV proof profile source_class"
                .to_string(),
        ));
    }
    if vault_bridge_route_policy_hash(profile) != policy_hash {
        return Err((
            "vault_bridge_policy_hash_mismatch",
            "vault bridge asset policy_hash must match the NAV proof profile route policy hash"
                .to_string(),
        ));
    }
    Ok(())
}
