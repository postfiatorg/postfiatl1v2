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

// Solana series carry independent signed pins. Keep this exclusion in sync
// with GovernanceState::active_vault_bridge_route_profile.
pub fn vault_bridge_nav_routes(
    governance: &postfiat_types::GovernanceState,
) -> impl Iterator<Item = &postfiat_types::VaultBridgeRouteProfileRecordV1> {
    let exit_hash = postfiat_types::solana_exit::registered(governance)
        .map(|(exit, _)| exit.profile_hash.as_str());
    governance
        .vault_bridge_route_profiles
        .iter()
        .filter(move |r| {
            r.profile.solana.is_none()
                && !(matches!(
                    r.profile_hash.as_str(),
                    postfiat_types::solana_exit::PROFILE_HASH
                        | postfiat_types::solana_exit::TESTNET_PROFILE_HASH
                ) && exit_hash == Some(r.profile_hash.as_str()))
        })
}

impl<'g> AssetExecutionRules<'g> {
    fn locked_route_authority(self, height: u64) -> Option<&'g postfiat_types::GovernanceState> {
        self.bridge_governance.filter(|g| {
            self.vault_bridge_proof_lock_v1_active(height)
                && g.vault_bridge_route_authority_activation_height()
                    .is_some_and(|h| height >= h)
        })
    }

    /// The active EVM route lookup excludes Solana. For subscriptions backed
    /// by a verified Solana receipt, use its own governed series instead.
    pub fn active_solana_nav_subscription_route(
        self,
        ledger: &LedgerState,
        operation: &VaultBridgeNavSubscriptionAllocateOperation,
        height: u64,
    ) -> Option<&'g postfiat_types::VaultBridgeRouteProfileRecordV1> {
        let governance = self.locked_route_authority(height)?;
        let receipt = ledger.vault_bridge_receipt(&operation.settlement_receipt_id)?;
        if receipt.solana_deposit_evidence.is_none()
            || receipt.asset_id != operation.settlement_asset_id
            || receipt.bucket_id != operation.settlement_bucket_id
        {
            return None;
        }
        let route = governance
            .authorized_vault_bridge_route_profile(&receipt.asset_id, &receipt.policy_hash)
            .ok()?;
        let profile = &route.profile;
        (profile.solana.is_some()
            && profile.source_domain() == receipt.source_domain
            && (profile.activation_height..profile.expires_at_height).contains(&height)
            && !ledger.solana_route_superseded(profile))
            .then_some(route)
    }
}

/// None means neither protected nor governed. A proof-backed asset stays
/// protected even without a route, and expiry never restores issuer discretion.
fn protected_vault_bridge_routes<'g>(
    active: Option<&NavProofProfile>,
    asset_id: &str,
    authority: Option<&'g postfiat_types::GovernanceState>,
) -> Option<Vec<&'g postfiat_types::VaultBridgeRouteProfileRecordV1>> {
    let routes: Vec<_> = authority
        .into_iter()
        .flat_map(vault_bridge_nav_routes)
        .filter(|r| r.profile.asset_id == asset_id)
        .collect();
    let protected = active.is_some_and(|p| {
        p.source_class
            .starts_with(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
            && vault_bridge_proof_verifier(&p.verifier_kind)
    });
    (protected || !routes.is_empty()).then_some(routes)
}

fn ensure_vault_bridge_registration(
    ledger: &LedgerState,
    operation: &postfiat_types::NavAssetRegisterOperation,
    candidate: Option<&NavProofProfile>,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let authority = rules.locked_route_authority(height);
    let existing = ledger.nav_asset(&operation.asset_id);
    let active = existing.and_then(|asset| nav_profile_for_asset(ledger, asset));
    let Some(routes) = protected_vault_bridge_routes(active, &operation.asset_id, authority) else {
        return Ok(());
    };
    let governed = !routes.is_empty();
    let profile = candidate
        .filter(|p| {
            vault_bridge_proof_verifier(&p.verifier_kind)
                && (!governed || !p.vault_bridge_route_policy_hash.is_empty())
                && p.source_class
                    .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
                    .is_some_and(|domain| !domain.is_empty())
        })
        .ok_or_else(|| {
            (
                "vault_bridge_proof_required",
                "expected a vault bridge proof profile".into(),
            )
        })?;

    // Governance checks the NAV binding *before* committing the next route.
    // A fresh hash may be staged, but it cannot authorize ingress. Reusing a
    // committed hash must preserve its entire verifier contract.
    let policy = vault_bridge_route_policy_hash(profile);
    if let Some(g) = authority.filter(|_| routes.iter().any(|r| r.profile_hash == policy)) {
        g.authorized_vault_bridge_route_profile(&operation.asset_id, policy)
            .and_then(|r| validate_route_nav_profile(&r.profile, policy, profile))
            .map_err(|error| ("vault_bridge_route_authority_mismatch", error))?;
    } else if profile.registered_by != operation.issuer
        && profile.registered_by != operation.reserve_operator
    {
        return Err((
            "vault_bridge_proof_required",
            "unapproved profiles must be registered by the issuer or reserve operator".into(),
        ));
    }

    if let Some(old) = existing.filter(|a| {
        a.issuer == operation.issuer
            && (a.reserve_operator != operation.reserve_operator
                || a.proof_profile != operation.proof_profile)
    }) {
        ensure_pinned_policies_preserved(ledger, old, operation, height, authority)?;
    }
    Ok(())
}

/// A sibling of the bound profile can strand the next rotation even before
/// the first deposit. Historical policies only need protection while live.
fn ensure_vault_bridge_profile_register_preserves_pinned_policies(
    ledger: &LedgerState,
    profile: &NavProofProfile,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let Some(domain) = profile
        .source_class
        .strip_prefix(VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX)
        .filter(|domain| !domain.is_empty())
    else {
        return Ok(());
    };
    let policy = vault_bridge_route_policy_hash(profile);
    if policy.is_empty() {
        return Ok(());
    }
    let authority = rules.locked_route_authority(height);
    let ambiguous = || {
        (
            "ambiguous_vault_bridge_pinned_profile",
            "vault bridge source and route policy are already in use".into(),
        )
    };
    for asset in &ledger.nav_assets {
        if profile.registered_by != asset.issuer && profile.registered_by != asset.reserve_operator
        {
            continue;
        }
        let active = nav_profile_for_asset(ledger, asset);
        let same_route = active.is_some_and(|bound| {
            bound.source_class == profile.source_class
                && vault_bridge_route_policy_hash(bound) == policy
        });
        if protected_vault_bridge_routes(active, &asset.asset_id, authority).is_none() {
            continue;
        }
        if same_route {
            return Err(ambiguous());
        }
        // A fresh route has no historical verifier to protect. Avoid walking
        // the deposit and allocation history when staging its first profile.
        let Ok(before) =
            vault_bridge_profile_for_pinned_policy(ledger, asset, domain, policy, authority)
        else {
            continue;
        };
        check_live_vault_bridge_policies(
            ledger,
            asset,
            height,
            authority,
            Some((domain, policy, before)),
            |_, _, _| Err(ambiguous()),
        )?;
    }
    Ok(())
}

fn ensure_pinned_policies_preserved(
    ledger: &LedgerState,
    old: &NavTrackedAsset,
    operation: &postfiat_types::NavAssetRegisterOperation,
    height: u64,
    authority: Option<&postfiat_types::GovernanceState>,
) -> Result<(), (&'static str, String)> {
    let candidate_asset = NavTrackedAsset {
        reserve_operator: operation.reserve_operator.clone(),
        proof_profile: operation.proof_profile.clone(),
        valuation_unit: operation.valuation_unit.clone(),
        redemption_account: operation.redemption_account.clone(),
        ..old.clone()
    };
    let preserve = |domain: &str, policy: &str, before: &NavProofProfile| {
        match vault_bridge_profile_for_pinned_policy(ledger, &candidate_asset, domain, policy, authority) {
            Ok(after) if after.profile_id == before.profile_id => Ok(()),
            Err(error @ ("ambiguous_vault_bridge_pinned_profile", _)) => Err(error),
            _ if old.reserve_operator != operation.reserve_operator => Err((
                "vault_bridge_operator_pinned",
                "reserve operator is still needed to resolve a pinned bridge policy".into(),
            )),
            _ => Err((
                "ambiguous_vault_bridge_pinned_profile",
                "vault bridge lifecycle source/policy profile would not resolve to the same verifier after rotation".into(),
            )),
        }
    };

    check_live_vault_bridge_policies(ledger, old, height, authority, None, preserve)
}

/// Registration and rotation must agree about the lifetime of every pin.
/// Index claims and pending withdrawals once for the asset, including claims
/// whose supply allocation has subsequently been released.
fn check_live_vault_bridge_policies(
    ledger: &LedgerState,
    asset: &NavTrackedAsset,
    height: u64,
    authority: Option<&postfiat_types::GovernanceState>,
    only: Option<(&str, &str, &NavProofProfile)>,
    mut check: impl FnMut(&str, &str, &NavProofProfile) -> Result<(), (&'static str, String)>,
) -> Result<(), (&'static str, String)> {
    let resolve = |domain: &str, policy: &str| {
        if let Some((source, hash, profile)) = only {
            return (source == domain && hash == policy).then_some(profile);
        }
        vault_bridge_profile_for_pinned_policy(ledger, asset, domain, policy, authority).ok()
    };
    let claimed: std::collections::BTreeSet<_> = ledger
        .vault_bridge_allocations
        .iter()
        .filter(|a| a.asset_id == asset.asset_id)
        .filter_map(|a| a.consumer_id.strip_prefix("vault_bridge_deposit_claim:"))
        .collect();
    for deposit in ledger
        .vault_bridge_deposits
        .iter()
        .filter(|d| d.asset_id == asset.asset_id)
    {
        let domain = deposit.evidence.source_domain();
        let Some(before) = resolve(&domain, &deposit.policy_hash) else {
            continue;
        };
        if vault_bridge_deposit_needs_pinned_policy(
            ledger,
            deposit,
            before,
            height,
            claimed.contains(deposit.evidence_root.as_str()),
        ) {
            check(&domain, &deposit.policy_hash, before)?;
        }
    }
    for receipt in ledger.vault_bridge_receipts.iter().filter(|r| {
        r.asset_id == asset.asset_id
            && matches!(
                r.status.as_str(),
                VAULT_BRIDGE_RECEIPT_STATUS_PENDING | VAULT_BRIDGE_RECEIPT_STATUS_FINALIZED
            )
    }) {
        let Some(before) = resolve(&receipt.source_domain, &receipt.policy_hash) else {
            continue;
        };
        if ensure_vault_bridge_receipt_fresh(before, receipt, height).is_ok() {
            check(&receipt.source_domain, &receipt.policy_hash, before)?;
        }
    }

    for bucket in live_vault_bridge_buckets(ledger, &asset.asset_id) {
        if let Some(before) = resolve(&bucket.source_domain, &bucket.policy_hash) {
            check(&bucket.source_domain, &bucket.policy_hash, before)?;
        }
    }
    Ok(())
}

fn live_vault_bridge_buckets<'a>(
    ledger: &'a LedgerState,
    asset_id: &'a str,
) -> impl Iterator<Item = &'a VaultBridgeBucketState> {
    let pending: std::collections::BTreeSet<_> = ledger
        .vault_bridge_redemptions
        .iter()
        .filter(|r| r.asset_id == asset_id && r.state == VAULT_BRIDGE_REDEMPTION_STATE_PENDING)
        .map(|r| r.bucket_id.as_str())
        .collect();
    // Gross receipts are historical. Settlement drains the counted balance
    // and queue without changing bucket status or deleting the audit trail.
    ledger.vault_bridge_bucket_states.iter().filter(move |b| {
        b.asset_id == asset_id
            && (b.counted_value_atoms > 0
                || b.outstanding_vault_bridge_atoms > 0
                || b.nav_subscription_allocations_atoms > 0
                || b.other_allocations_atoms > 0
                || b.redemption_queue_atoms > 0
                || pending.contains(b.bucket_id.as_str()))
    })
}

fn vault_bridge_deposit_needs_pinned_policy(
    ledger: &LedgerState,
    deposit: &VaultBridgeDepositRecord,
    before: &NavProofProfile,
    height: u64,
    already_claimed: bool,
) -> bool {
    use postfiat_types::{
        ARC_EXCLUSION_REQUESTED, FAST_INGRESS_MINT_STATUS_ESCROWED, FAST_INGRESS_MINT_STATUS_FINAL,
        FAST_INGRESS_MINT_STATUS_RELEASED_UNCONFIRMED,
    };

    let unexpired = height <= deposit.expires_at_height;

    if deposit.source_proof_kind == NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1 {
        let mint = ledger
            .fast_ingress_campaigns
            .iter()
            .filter(|c| {
                c.asset_id == deposit.asset_id && c.route_profile_hash == deposit.policy_hash
            })
            .flat_map(|c| &c.mints)
            .find(|m| m.deposit_id == deposit.evidence.deposit_id);
        // Escrow and unconfirmed exposure outlive the ordinary claim window.
        return match mint {
            Some(mint) => match mint.status.as_str() {
                FAST_INGRESS_MINT_STATUS_ESCROWED
                | FAST_INGRESS_MINT_STATUS_RELEASED_UNCONFIRMED => true,
                FAST_INGRESS_MINT_STATUS_FINAL => !mint.claimed && !already_claimed && unexpired,
                _ => false,
            },
            None => {
                !already_claimed
                    && unexpired
                    && matches!(
                        deposit.status.as_str(),
                        VAULT_BRIDGE_DEPOSIT_STATUS_PENDING | VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED
                    )
            }
        };
    }

    let within_snapshot_age = before.max_snapshot_age_blocks == 0
        || height
            <= deposit
                .submitted_at_height
                .saturating_add(before.max_snapshot_age_blocks);
    let consensus_verified =
        vault_bridge_source_proof_is_consensus_verified(&deposit.source_proof_kind);

    match deposit.status.as_str() {
        ARC_EXCLUSION_REQUESTED => true,
        _ if already_claimed => false,
        VAULT_BRIDGE_DEPOSIT_STATUS_PENDING => {
            (unexpired
                && (within_snapshot_age
                    || (!consensus_verified
                        && before.verifier_kind == NAV_PROFILE_VERIFIER_MULTI_FETCH)))
                || (!consensus_verified
                    && before.challenge_window_blocks > 0
                    && height
                        < deposit
                            .submitted_at_height
                            .saturating_add(before.challenge_window_blocks))
        }
        // Renewal of a stale deposit uses the active profile.
        VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED => unexpired && within_snapshot_age,
        _ => false,
    }
}

/// A staged rotation, or a mismatched binding inherited at activation, cannot
/// authorize new ingress. Existing lifecycle operations use their pinned policy.
fn ensure_vault_bridge_ingress_profile(
    ledger: &LedgerState,
    asset_id: &str,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    let Some(governance) = rules.locked_route_authority(height) else {
        return Ok(());
    };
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

fn vault_bridge_deposit_has_proof(record: &VaultBridgeDepositRecord) -> bool {
    (vault_bridge_source_proof_is_consensus_verified(&record.source_proof_kind)
        || record.source_proof_kind == NAV_PROFILE_VERIFIER_SP1_ARBITRUM_BONDED_V1)
        && !record.source_proof_hash.is_empty()
        && !record.source_public_values_hash.is_empty()
}

/// The binding can change between the vote and activation. A legacy
/// observer record cannot acquire proof authority just because the issuer
/// later restores the correct profile. Proof-bearing records remain pinned.
fn ensure_locked_vault_bridge_deposit_proof(
    ledger: &LedgerState,
    record: &VaultBridgeDepositRecord,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    if rules.locked_route_authority(height).is_none() || vault_bridge_deposit_has_proof(record) {
        return Ok(());
    }
    ensure_vault_bridge_ingress_profile(ledger, &record.asset_id, rules, height)?;
    if ledger
        .nav_asset(&record.asset_id)
        .and_then(|asset| nav_profile_for_asset(ledger, asset))
        .is_some_and(|p| vault_bridge_proof_verifier(&p.verifier_kind))
    {
        return Err((
            "vault_bridge_proof_required",
            "a governed proof route requires a proof-backed deposit".into(),
        ));
    }
    Ok(())
}

/// Solana evidence is stored only after proof verification. EVM receipts
/// carry the event but rely on the finalized deposit for proof commitments.
fn ensure_locked_vault_bridge_receipt_proof(
    ledger: &LedgerState,
    receipt: &VaultBridgeReceipt,
    bucket: &VaultBridgeBucketState,
    rules: AssetExecutionRules<'_>,
    height: u64,
) -> Result<(), (&'static str, String)> {
    if !rules.vault_bridge_proof_lock_v1_active(height) || receipt.solana_deposit_evidence.is_some() {
        return Ok(());
    }
    let evidence = receipt.bridge_deposit_evidence.as_ref().ok_or_else(|| {
        (
            "missing_vault_bridge_deposit_evidence",
            "vault bridge receipt requires deposit evidence".into(),
        )
    })?;
    let root = vault_bridge_deposit_evidence_root(evidence)
        .map_err(|error| ("bad_vault_bridge_deposit_evidence", error))?;
    let deposit = ledger
        .vault_bridge_deposit(&receipt.asset_id, &root)
        .filter(|d| {
            d.status == VAULT_BRIDGE_DEPOSIT_STATUS_FINALIZED
                && d.policy_hash == receipt.policy_hash
                && d.policy_hash == bucket.policy_hash
                && d.evidence == *evidence
        })
        .ok_or_else(|| {
            (
                "vault_bridge_deposit_not_finalized",
                "vault bridge receipt requires a matching finalized deposit".into(),
            )
        })?;
    ensure_locked_vault_bridge_deposit_proof(ledger, deposit, rules, height)
}

// Profile IDs can differ on fields outside the route contract (e.g. tolerance).
// Choose a stable representative independent of the binding and registry order.
fn approved_vault_bridge_profile<'a>(
    ledger: &'a LedgerState,
    route: &postfiat_types::VaultBridgeRouteProfileRecordV1,
    source_domain: &str,
) -> Option<&'a NavProofProfile> {
    if source_domain != route.profile.source_domain() {
        return None;
    }
    ledger
        .nav_proof_profiles
        .iter()
        .filter(|p| {
            vault_bridge_route_policy_hash(p) == route.profile_hash
                && validate_route_nav_profile(&route.profile, &route.profile_hash, p).is_ok()
        })
        .min_by_key(|p| &p.profile_id)
}

/// Ratification must leave every live NAV bucket resolvable, even after rotation.
pub fn validate_live_vault_bridge_profiles(
    governance: &postfiat_types::GovernanceState,
    ledger: &LedgerState,
    asset_id: &str,
) -> Result<(), String> {
    for bucket in live_vault_bridge_buckets(ledger, asset_id) {
        let route =
            governance.authorized_vault_bridge_route_profile(asset_id, &bucket.policy_hash)?;
        // Solana backing has its own signed pins, independent of the NAV registry.
        if route.profile.solana.is_some()
            || postfiat_types::solana_exit::registered(governance)
                .is_some_and(|(exit, _)| exit.profile_hash == bucket.policy_hash)
        {
            continue;
        }
        if approved_vault_bridge_profile(ledger, route, &bucket.source_domain).is_none() {
            return Err(format!(
                "live bucket {} has no matching approved NAV proof profile",
                bucket.bucket_id
            ));
        }
    }
    Ok(())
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
    authority: Option<&postfiat_types::GovernanceState>,
) -> Result<&'a NavProofProfile, (&'static str, String)> {
    ensure_vault_bridge_asset_registration(ledger, nav_asset)?;
    let missing = || {
        (
            "missing_vault_bridge_pinned_profile",
            "vault bridge lifecycle references a source/policy profile that is not registered"
                .to_string(),
        )
    };
    // The approved contract is immutable even after expiry or rotation. Never
    // fall back to a registrant's mismatched profile for a governed hash.
    if let Some(g) = authority.filter(|g| {
        vault_bridge_nav_routes(g)
            .any(|r| r.profile.asset_id == nav_asset.asset_id && r.profile_hash == policy_hash)
    }) {
        let route = g
            .authorized_vault_bridge_route_profile(&nav_asset.asset_id, policy_hash)
            .map_err(|error| ("vault_bridge_route_authority_mismatch", error))?;
        return approved_vault_bridge_profile(ledger, route, source_domain).ok_or_else(missing);
    }
    // Preserve the legacy registrant filter and active-ID tie break.
    let expected_source_class =
        format!("{VAULT_BRIDGE_PROFILE_SOURCE_CLASS_PREFIX}{source_domain}");
    let mut matches = ledger
        .nav_proof_profiles
        .iter()
        .filter(|profile| {
            profile.source_class == expected_source_class
                && vault_bridge_route_policy_hash(profile) == policy_hash
                && (profile.registered_by == nav_asset.issuer
                    || profile.registered_by == nav_asset.reserve_operator)
        })
        .peekable();
    let first = matches.next().ok_or_else(missing)?;
    let profile = if first.profile_id == nav_asset.proof_profile || matches.peek().is_none() {
        first
    } else {
        matches
            .find(|p| p.profile_id == nav_asset.proof_profile)
            .ok_or_else(|| {
                (
                    "ambiguous_vault_bridge_pinned_profile",
                    "vault bridge lifecycle source/policy profile resolves ambiguously".to_string(),
                )
            })?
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
