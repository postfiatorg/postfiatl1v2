//! Project H-1 once. The signed prefix remains the archive. Only effective
//! rows enter subsequent lookups, including supersession and cancellation.
use super::*;
use postfiat_types::PolicyCutover;
#[cfg(all(test, feature = "new-devnet-accounts"))]
pub(crate) mod fixture;

fn pending(c: &mut PolicyCutover, source: &str, value: &impl Serialize) {
    let id = hash_hex(
        "postfiat.policy.quarantine.v2",
        &serde_json::to_vec(&(&c.parent, source, value)).expect("typed record"),
    );
    c.pending.insert(id, source.to_owned());
}

// Destructure without a rest pattern. A new field must be assigned to
// either finalized data or an explicit schedule below before this builds.
macro_rules! inventory {
    ($state:ident, $ty:ident, finalized [$($fixed:ident),*], schedules [$($due:ident),*]) => {
        let $ty { $($fixed: _,)* $($due: _,)* } = $state;
    };
}

pub fn project(
    g: &Genesis,
    s: &mut GovernanceState,
    l: &mut LedgerState,
    h: u64,
    parent: &str,
) -> bool {
    if cobalt_authority::release_height(g) != Some(h) || s.policy_cutover.is_some() {
        return false;
    }
    #[cfg(all(test, feature = "new-devnet-accounts"))]
    fixture::populate(g, s, l, h);
    inventory!(s, GovernanceState, finalized [policy_cutover, account_governance_roster,
        account_governance_nonce, active_validator_count, active_validators,
        crypto_policy_version, bridge_witness_epoch, authority_mode, orchard_pool_paused,
        atomic_swap_paused, profile_governance_nonce, decision_history_v1,
        governance_agent_dry_run_records], schedules [everyday_retirement_height,
        account_parameters, scheduled_lane_control, scheduled_account_roster, validator_changes,
        validator_registry_updates, cobalt_authority_transitions, amendment_activation_records,
        amendment_supersession_records, amendment_rollback_records, vault_bridge_route_profiles,
        storage_commitment_activations, storage_commitment_cancellations, amendments]);
    inventory!(l, LedgerState, finalized [everyday_key_owners, accounts, asset_definitions,
        trustlines, escrows, nfts, offers, nav_assets, nav_reserve_packets, nav_cutoff, nav_flow,
        nav_ancestors, nav_redemptions, nav_proof_profiles, yolo_target_registrations,
        yolo_target_receipts, nav_attestors, market_ops_policies, market_ops_envelopes,
        fx_fix_states, fx_fix_reservations, vault_bridge_receipts, vault_bridge_bucket_states,
        vault_bridge_allocations, vault_bridge_redemptions, vault_bridge_deposits,
        pftl_uniswap_routes, pftl_uniswap_source_custody, collected_private_fees,
        pftl_uniswap_receipts, owned_objects, fastpay_recovery_reveals, fastpay_version_fences,
        fastpay_mint_version, fast_lane_reserves, fast_lane_deposit_receipts,
        redeemed_fast_lane_exit_claims, fast_lane_prepare_fences, fast_lane_checkpoint_anchors,
        fast_ingress_campaigns, external_lanes, nfts_by_id, used_nft_serials,
        nft_collection_policies, asset_bridge_holds], schedules [everyday_retirement_height,
        account_parameters, scheduled_lane_control, fastpay_recovery_policy,
        fastpay_recovery_committees, fast_lane_asset_rules, fast_lane_holder_permits,
        fastswap_policy_snapshots, fastswap_committees, fastswap_activation_height,
        revoked_fast_lane_holder_permits, ethereum_arbitrum_finality_states, arc_finality_states,
        beacon_finality_states, solana_route, additional_solana_routes]);
    // Route initialization and rolls are issuer transactions. Inventory and
    // owner principal are settled ledger entries, never scheduled decisions.
    use postfiat_types::{PftlUniswapConsensusRouteState, PftlUniswapRouteV2State};
    for route in l.pftl_uniswap_routes.iter() {
        inventory!(route, PftlUniswapConsensusRouteState, finalized [
            route_id, route_family, route_config_digest, route_trust_class, native_nav_asset_id,
            settlement_asset_id, handoff_controller, settlement_adapter, wrapped_navcoin_token,
            ethereum_chain_id, route_supply_cap_atoms, packet_notional_cap_atoms,
            latest_finalized_nav_epoch, return_finality_blocks, live_value_enabled,
            ethereum_verification_policy, authorized_valid_supply_atoms,
            pftl_spendable_supply_atoms, native_spendable_balances_atoms,
            ethereum_spendable_supply_atoms, other_registered_venue_supply_atoms,
            outstanding_bridge_claims_atoms, pending_return_import_claims_atoms,
            settlement_reserve_atoms, primary_subscription_nonces, export_packets,
            export_nonces, return_imports, paused, v2], schedules []);
        if let Some(v2) = &route.v2 {
            inventory!(v2, PftlUniswapRouteV2State, finalized [
                locked_owner_atoms, funding_sequence, route_schema_version, route_epoch,
                outbound_verification_class, return_verification_class, primary_market_policy,
                issue_capacity_used_atoms, redeem_capacity_used_atoms, non_nav_spread_atoms,
                active_reservations, export_entitlements, terminal_reservations,
                redemption_nonces], schedules []);
        }
    }
    let mut c = PolicyCutover {
        renewal_disabled: false,
        payouts_disabled: false,
        height: h,
        parent: parent.into(),
        pending: BTreeMap::new(),
    };
    let mut linked = BTreeSet::new();
    // Resolve cancellations before discarding their rows. Otherwise a
    // cancelled rotation could reappear when its cancelling retirement leaves.
    let journal = postfiat_types::validator_profile::effective_schedule(&s.validator_changes);
    let effective = journal
        .iter()
        .filter(|r| r.first_effective < h)
        .map(|r| r.nonce)
        .collect::<BTreeSet<_>>();
    for row in journal.iter().filter(|r| r.first_effective >= h) {
        pending(&mut c, "validator_changes", row);
    }
    s.validator_changes.retain(|r| effective.contains(&r.nonce));
    macro_rules! filter {
        ($state:ident, $rows:ident, $r:ident, $test:expr) => {
            $state.$rows.retain(|$r| {
                if $test {
                    pending(&mut c, stringify!($rows), $r);
                    false
                } else {
                    true
                }
            });
        };
    }
    filter!(s, validator_registry_updates, r, r.activation_height >= h);
    filter!(s, cobalt_authority_transitions, r, r.activation_height >= h);
    if let Some(row) = s.scheduled_account_roster.take() {
        if row.height >= h {
            pending(&mut c, "scheduled_account_roster", &row);
        } else {
            s.account_governance_roster = Some(row.roster);
        }
    }
    s.scheduled_lane_control = None;
    if let Some(row) = l
        .scheduled_lane_control
        .take()
        .filter(|r| r.effective_height >= h)
    {
        pending(&mut c, "scheduled_lane_control", &row);
    }
    if s.account_parameters
        .as_ref()
        .is_some_and(|p| p.successor.effective_height >= h)
    {
        pending(&mut c, "account_parameters", &s.account_parameters.take());
    }
    if s.everyday_retirement_height.is_some_and(|n| n >= h) {
        pending(
            &mut c,
            "everyday_retirement_height",
            &s.everyday_retirement_height.take(),
        );
    }
    let mut routes = BTreeSet::new();
    filter!(s, vault_bridge_route_profiles, r, {
        if r.profile.activation_height < h {
            linked.insert(r.governance_amendment_id.clone());
            false
        } else {
            routes.insert(r.profile_hash.clone());
            true
        }
    });
    // Cancelled pairs are historical and cannot take effect.
    linked.extend(
        s.storage_commitment_cancellations
            .iter()
            .map(|r| r.authorization_amendment_id.clone()),
    );
    filter!(s, storage_commitment_activations, r, {
        let keep = r.activation_height < h
            || s.storage_commitment_cancellations
                .iter()
                .any(|x| x.activation_id == r.activation_id);
        if keep {
            linked.insert(r.authorization_amendment_id.clone());
        }
        !keep
    });
    for lane in g.external_lanes() {
        let caps = s.external_lane_release_cap_amendments(&lane.id);
        // Only raises which actually matured before their successor count.
        for (i, cap) in caps.iter().enumerate() {
            let end = caps.get(i + 1).map_or(h - 1, |x| x.committed_height);
            if lane
                .release_cap_schedule_at(&caps[..=i], end)
                .active
                .is_some_and(|a| a.amendment_id == cap.amendment_id)
            {
                linked.insert(cap.amendment_id.clone());
            }
        }
        for m in s.external_lane_committee_amendments(&lane.id) {
            if m.committed_height.saturating_add(1) < h {
                linked.insert(m.amendment_id);
            }
        }
    }
    l.account_parameters.clone_from(&s.account_parameters);
    l.everyday_retirement_height = s.everyday_retirement_height;

    let swap = l.fastswap_activation_height.is_some_and(|at| at < h);
    if !swap && (l.fastswap_activation_height.is_some() || !l.fastswap_committees.is_empty()) {
        let at = l.fastswap_activation_height.take();
        pending(&mut c, "fastswap_bootstrap", &(at, &l.fastswap_committees));
        l.fastswap_committees.clear();
    }
    filter!(
        l,
        fast_lane_asset_rules,
        r,
        !swap || r.valid_from_height >= h
    );
    filter!(
        l,
        fast_lane_holder_permits,
        r,
        !swap || r.valid_from_height >= h
    );
    filter!(
        l,
        fastswap_policy_snapshots,
        r,
        !swap || r.valid_from_height >= h
    );
    let revoked = l
        .revoked_fast_lane_holder_permits
        .iter()
        .filter(|(_, at)| **at >= h)
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    for id in revoked {
        pending(
            &mut c,
            "revoked_fast_lane_holder_permits",
            &(&id, l.revoked_fast_lane_holder_permits.remove(&id)),
        );
    }
    if l.fastpay_recovery_policy
        .as_ref()
        .is_some_and(|p| p.activation_height >= h)
    {
        pending(
            &mut c,
            "fastpay_recovery_policy",
            &l.fastpay_recovery_policy.take(),
        );
    }
    filter!(
        l,
        fastpay_recovery_committees,
        r,
        l.fastpay_recovery_policy.is_none() || r.valid_from_height >= h
    );
    let mut fastpay = BTreeSet::new();
    if let Some(p) = &mut l.fastpay_recovery_policy {
        // A rotation commits the policy at filing, including any retirements
        // not yet effective. Match its original digest before projecting them.
        let mut versions = vec![p.clone()];
        for scheme in p.retired_schemes.keys() {
            for i in 0..versions.len() {
                let mut prior = versions[i].clone();
                prior.retired_schemes.remove(scheme);
                versions.push(prior);
            }
        }
        for committee in l.fastpay_recovery_committees.iter() {
            let mut filed = BTreeMap::new();
            for policy in &versions {
                let row = postfiat_types::FastPayRecoveryGovernancePayloadV1 {
                    policy: policy.clone(),
                    committee: committee.clone(),
                };
                if let Ok(id) = row.payload_id() {
                    let kind = format!(
                        "{}{id}",
                        postfiat_types::FASTPAY_RECOVERY_GOVERNANCE_KIND_PREFIX_V1
                    );
                    filed.insert(kind, &policy.retired_schemes);
                }
            }
            // The installation signs the whole policy. Later filings also
            // carry earlier retirements, including ones still pending at H.
            // Retain a filing when it introduced an effective retirement.
            let mut installed = false;
            let mut seen = BTreeSet::new();
            for row in &s.amendments {
                let Some(schemes) = filed.get(&row.kind) else {
                    continue;
                };
                let mut keep = !installed;
                installed = true;
                for (scheme, at) in *schemes {
                    if seen.insert(scheme) && *at < h {
                        keep = true;
                    }
                }
                if keep {
                    fastpay.insert(row.kind.clone());
                }
            }
        }
        p.retired_schemes.retain(|scheme, at| {
            if *at < h {
                return true;
            }
            pending(&mut c, "fastpay_retirement", &(scheme, *at));
            false
        });
    }

    l.ethereum_arbitrum_finality_states
        .retain(|r| !routes.contains(&r.route_profile_hash));
    l.arc_finality_states
        .retain(|r| !routes.contains(&r.route_profile_hash));
    l.beacon_finality_states
        .retain(|r| !routes.contains(&r.route_profile_hash));
    if let Some(row) = l
        .solana_route
        .as_ref()
        .filter(|r| r.profile.activation_height >= h)
    {
        pending(&mut c, "solana_route", row);
        l.solana_route = postfiat_types::ledger_option(None);
    }
    let obsolete = l
        .additional_solana_routes
        .iter()
        .filter(|(_, r)| r.profile.activation_height >= h)
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    for id in obsolete {
        pending(
            &mut c,
            "additional_solana_routes",
            &(&id, l.additional_solana_routes.remove(&id)),
        );
    }

    // Re-derive every predecessor edge and record id from the retained
    // prefix. The archived blocks still contain the original filings.
    use postfiat_consensus_cobalt::{validate_signing_kind, AmendmentTiming::*};
    let mut replay = g.initial_governance();
    let domain = cobalt_domain(g);
    let records = std::mem::take(&mut s.amendment_activation_records);
    // Resolve latest-wins gates before filtering by date. The other height
    // kinds use earliest-wins or a per-asset schedule and retain their history.
    use postfiat_types as t;
    let eligible = |a: &postfiat_types::GovernanceAmendment| {
        !a.paused
            && a.activation_height < h
            && a.veto_until_height < h
            && records
                .iter()
                .any(|r| r.amendment_id == a.amendment_id && r.activated_height < h)
    };
    fn gate(kind: &str) -> &str {
        if postfiat_types::is_pq_rehearsal_kind(kind) {
            postfiat_types::PQ_REHEARSAL_V1
        } else {
            kind
        }
    }
    let latest = s
        .amendments
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            eligible(a)
                && matches!(
                    gate(&a.kind),
                    t::PQ_REHEARSAL_V1
                        | t::GOVERNANCE_KIND_REQUIRE_MEMO_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_REQUIRE_MEMO_V2_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_REJECTED_TX_FEE_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_REJECTED_TX_FEE_V2_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_BRIDGE_VERIFICATION_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_PFUSDC_SOURCE_SERIES_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_YOLO_TARGET_ACTIVATION_HEIGHT
                        | t::GOVERNANCE_KIND_ATOMIC_SWAP_ACTIVATION_HEIGHT
                )
        })
        .map(|(i, a)| (gate(&a.kind).to_owned(), i))
        .collect::<BTreeMap<_, _>>();
    for (i, a) in std::mem::take(&mut s.amendments).into_iter().enumerate() {
        let record = records.iter().find(|r| r.amendment_id == a.amendment_id);
        let Some(record) = record else {
            pending(&mut c, "amendments", &a);
            continue;
        };
        let effective = !a.paused
            && a.activation_height < h
            && a.veto_until_height < h
            && record.activated_height < h
            && match validate_signing_kind(&domain, &a.kind, a.activation_height) {
                Ok(Immediate | Inclusion) => true,
                Ok(ValueHeight) => {
                    u64::from(a.value) < h && latest.get(gate(&a.kind)).is_none_or(|n| *n == i)
                }
                Ok(QuotaParameter) => {
                    record.activated_height.saturating_add(
                        postfiat_types::pq_proof_quota::PQ_QUOTA_ACTIVATION_LEAD_BLOCKS,
                    ) < h
                }
                Ok(Lane | Storage | Route) => linked.contains(&a.amendment_id),
                Ok(FastPay) => fastpay.contains(&a.kind),
                Ok(FastSwap) => swap,
                Err(_) => false,
            };
        if !effective {
            pending(&mut c, "amendments", &a);
        } else {
            crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
                &mut replay,
                a,
                &record.batch_id,
                record.activated_height,
            );
        }
    }
    s.amendments = replay.amendments;
    s.amendment_activation_records = replay.amendment_activation_records;
    s.amendment_supersession_records = replay.amendment_supersession_records;
    s.amendment_rollback_records = replay.amendment_rollback_records;
    s.crypto_policy_version = replay.crypto_policy_version;
    s.bridge_witness_epoch = replay.bridge_witness_epoch;
    s.orchard_pool_paused = replay.orchard_pool_paused;
    s.atomic_swap_paused = replay.atomic_swap_paused;
    s.policy_cutover = Some(c);
    true
}

#[cfg(test)]
#[test]
fn voting_rule2_rehearsal_postponement_covers_all_fee_variants() {
    use postfiat_types as t;
    let g = Genesis::new_with_validator_count("rehearsal", 6);
    let mut state = g.initial_governance();
    let ids = active_validator_ids(&state).unwrap();
    let mut domain = cobalt_domain(&g);
    domain.chain_id = t::PQ_REHEARSAL_CHAIN_ID.into();
    domain.genesis_hash = t::PQ_REHEARSAL_GENESIS_HASH.into();
    for (kind, value, block) in [
        (t::PQ_REHEARSAL_V1, 6, 2),
        ("pq_payment_rehearsal_v1:fee:7", 7, 3),
        ("pq_payment_rehearsal_v1:fee:8", 20, 4),
    ] {
        let row = postfiat_consensus_cobalt::ratify_governance_amendment(
            &domain,
            &EssentialSubsetConfig::all_of(ids.clone()),
            kind,
            value,
            ids.clone(),
        )
        .unwrap();
        crate::execution_actions::apply_governance_amendment_with_lifecycle_records(
            &mut state, row, "fixture", block,
        );
    }
    cobalt_authority::TEST_RELEASE.set(Some(10));
    assert!(project(
        &g,
        &mut state,
        &mut LedgerState::default(),
        10,
        &"aa".repeat(48)
    ));
    cobalt_authority::TEST_RELEASE.set(None);
    assert!(state.amendments.is_empty());
    assert_eq!(state.policy_cutover.unwrap().pending.len(), 3);
}
