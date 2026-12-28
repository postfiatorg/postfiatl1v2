pub(super) const LEDGER_ENGINE_STATE_DOMAIN: &str = "postfiat.replicated_state.v3";

pub(super) use super::state_commitment_governance::*;
use super::*;
use sha3::{Digest, Sha3_384};

pub(super) trait CanonicalSink {
    fn write_bytes(&mut self, bytes: &[u8]);

    fn decimal(&mut self, mut value: u128) {
        let mut digits = [0; 39];
        let mut start = digits.len();
        loop {
            start -= 1;
            digits[start] = b'0' + (value % 10) as u8;
            value /= 10;
            if value == 0 {
                break;
            }
        }
        self.write_bytes(&digits[start..]);
    }
}

impl CanonicalSink for Vec<u8> {
    fn write_bytes(&mut self, bytes: &[u8]) {
        self.extend_from_slice(bytes);
    }
}

// Sha3_384 already buffers partial rate blocks inline.
struct StreamingCanonicalHasher(Sha3_384);

impl StreamingCanonicalHasher {
    fn new(domain: &str) -> Self {
        let mut hash = Sha3_384::new();
        hash.update(domain.as_bytes());
        hash.update([0]);
        Self(hash)
    }

    fn finish(self) -> String {
        postfiat_crypto_provider::bytes_to_hex(&self.0.finalize())
    }
}

impl CanonicalSink for StreamingCanonicalHasher {
    fn write_bytes(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

// Preserve stable ordering for ties. Already ordered collections need no scratch space.
fn for_each_sorted<'a, T: 'a>(
    values: impl IntoIterator<Item = &'a T> + Copy,
    cmp: impl Fn(&T, &T) -> std::cmp::Ordering,
    mut visit: impl FnMut(&T),
) {
    if values.into_iter().is_sorted_by(|a, b| !cmp(a, b).is_gt()) {
        values.into_iter().for_each(visit);
    } else {
        let mut refs: Vec<_> = values.into_iter().collect();
        refs.sort_by(|a, b| cmp(a, b));
        for value in refs {
            visit(value);
        }
    }
}

fn append_sorted_strings(bytes: &mut impl CanonicalSink, label: &str, values: &[String]) {
    append_canonical_usize(bytes, &format!("{label}_count"), values.len());
    if values.is_sorted() {
        for value in values {
            append_canonical_str(bytes, label, value);
        }
    } else {
        let mut refs: Vec<_> = values.iter().map(String::as_str).collect();
        refs.sort_unstable();
        for value in refs {
            append_canonical_str(bytes, label, value);
        }
    }
}

/// Project the authenticated parent before speculative or ordered writes.
/// Its header root is committed for the first time in the child.
pub(crate) fn checkpoint_nav_parent(
    store: &NodeStore,
    tip: &ChainTipState,
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &mut LedgerState,
    shielded: &ShieldedState,
) -> io::Result<()> {
    let Some(gate) =
        postfiat_types::navcoin_overlay_guardrails_v1_activation_height(genesis, governance)
            .filter(|&g| g != 0 && !ledger.nav_assets.is_empty())
    else {
        return Ok(());
    };
    if tip.height >= gate {
        // Admission and block construction share a finalized parent. Cache
        // only its projection, keyed by the authenticated root and gate.
        // A speculative FastPay ledger must never populate this cache.
        static LAST: std::sync::Mutex<Option<(u64, postfiat_types::NavCutoffAncestorV1)>> =
            std::sync::Mutex::new(None);
        let cached = LAST.lock().unwrap().as_ref().and_then(|(g, a)| {
            (*g == gate && a.height == tip.height && a.ancestor_ledger_root == tip.state_root)
                .then(|| a.clone())
        });
        let ancestor = if let Some(a) = cached {
            a
        } else {
            // Release the cache lock before taking any store locks.
            let parent = store.read_block_ledger()?;
            let a = postfiat_execution::project_nav_parent_with_governance(
                &parent,
                shielded.asset_orchard_balances(),
                tip.height,
                &tip.state_root,
                gate,
                Some(governance),
            );
            *LAST.lock().unwrap() = Some((gate, a.clone()));
            a
        };
        postfiat_execution::install_nav_parent(ledger, ancestor);
    }
    Ok(())
}

pub(super) fn effective_storage_commitment_activation_height(
    genesis: &Genesis,
    governance: &GovernanceState,
) -> Option<u64> {
    genesis
        .ordered_history_v2_activation_height
        .or_else(|| governance.storage_commitment_activation_height())
}

pub(crate) fn require_validator_ledger_profile(genesis: &Genesis) -> io::Result<()> {
    if genesis.ledger_engine_activation_height.is_some() {
        #[cfg(feature = "keyed-ledger")]
        crate::keyed_ledger::install_ledger_reader();
        #[cfg(not(feature = "keyed-ledger"))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "genesis requires a keyed-ledger node",
        ));
    }
    Ok(())
}

#[cfg(test)]
thread_local! {
    pub(super) static BLOCK_ROOT_HASHES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    #[cfg(test)]
    BLOCK_ROOT_HASHES.with(|count| count.set(count.get() + 1));
    replicated_state_root_with_nav_completeness(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        false,
    )
}

pub(super) fn replicated_state_root_v2(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_history: &postfiat_storage::OrderedHistoryCommitment,
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    // Standalone history verification has a typed state and no writable engine.
    #[cfg(feature = "keyed-ledger")]
    if genesis.ledger_engine_activation_height.is_some() {
        let wrapped = crate::keyed_ledger::wrapped_ledger_root(genesis, ledger)?;
        return ordered_history_state_root(
            genesis,
            governance,
            ledger,
            ordered_history,
            shielded,
            bridge,
            Some(&wrapped),
        );
    }
    ordered_history_state_root(
        genesis,
        governance,
        ledger,
        ordered_history,
        shielded,
        bridge,
        None,
    )
}

/// Shared v2/v3 envelope. A caller selecting v3 supplies the wrapped component
/// from its authenticated engine or the unsigned preview of locally executed changes.
pub(crate) fn ordered_history_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_history: &postfiat_storage::OrderedHistoryCommitment,
    shielded: &ShieldedState,
    bridge: &BridgeState,
    ledger_engine_root: Option<&[u8; 48]>,
) -> io::Result<String> {
    let inner = ordered_history_inner_root(
        genesis,
        governance,
        ledger,
        ordered_history,
        shielded,
        bridge,
        ledger_engine_root,
    )?;
    pq_post_root(
        genesis,
        &genesis_hash(genesis),
        governance,
        shielded,
        ordered_history.count,
        inner,
    )
}

fn ordered_history_inner_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_history: &postfiat_storage::OrderedHistoryCommitment,
    shielded: &ShieldedState,
    bridge: &BridgeState,
    ledger_engine_root: Option<&[u8; 48]>,
) -> io::Result<String> {
    #[cfg(test)]
    BLOCK_ROOT_HASHES.with(|count| count.set(count.get() + 1));
    assert_genesis_commitment_inventory_complete(genesis);
    #[cfg(feature = "keyed-ledger")]
    if ledger_engine_root.is_some() {
        crate::keyed_ledger::validation::check_issued_caps(ledger, shielded)?;
    } else {
        verify_global_issued_asset_supply_caps_with_non_nav_spread(ledger, shielded, true)?;
    }
    #[cfg(not(feature = "keyed-ledger"))]
    verify_global_issued_asset_supply_caps_with_non_nav_spread(ledger, shielded, true)?;
    let genesis_hash_hex = genesis_hash(genesis);
    ordered_history.validate_domain(
        &genesis.chain_id,
        &genesis_hash_hex,
        genesis.protocol_version,
    )?;
    let activation_height = effective_storage_commitment_activation_height(genesis, governance)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "ordered-history v2 commitment has no activation height",
            )
        })?;
    if ordered_history.count < activation_height {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ordered-history v2 commitment is below its activation height",
        ));
    }
    let commit_fastlane_state = genesis
        .replicated_state_v2_activation_height
        .or_else(|| governance.replicated_state_v2_activation_height())
        .is_some_and(|height| ordered_history.count >= height);
    let domain = match (
        genesis.ledger_engine_activation_height,
        genesis.ledger_engine_row_version,
        ledger_engine_root,
    ) {
        (None, None, None) => "postfiat.replicated_state.v2",
        (Some(1), Some(1), Some(_)) if commit_fastlane_state && ordered_history.count >= 1 => {
            LEDGER_ENGINE_STATE_DOMAIN
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ledger engine component does not match the genesis profile",
            ))
        }
    };
    let mut state_bytes = StreamingCanonicalHasher::new(domain);
    append_canonical_str(&mut state_bytes, "chain_id", &genesis.chain_id);
    append_canonical_str(&mut state_bytes, "genesis_hash", &genesis_hash_hex);
    append_canonical_u32(
        &mut state_bytes,
        "protocol_version",
        genesis.protocol_version,
    );
    append_governance_state(&mut state_bytes, governance);
    if let Some(root) = ledger_engine_root {
        validate_engine_ledger_commitments(ledger)?;
        append_canonical_bytes_commitment(&mut state_bytes, "ledger_engine_root", root);
    } else {
        append_ledger_state(
            &mut state_bytes,
            ledger,
            true,
            true,
            false,
            false,
            commit_fastlane_state,
            false,
            false,
        )?;
    }
    append_canonical_str(
        &mut state_bytes,
        "ordered_history_schema",
        &ordered_history.schema,
    );
    append_canonical_u64(
        &mut state_bytes,
        "ordered_history_count",
        ordered_history.count,
    );
    append_canonical_str(
        &mut state_bytes,
        "ordered_history_accumulator",
        &ordered_history.accumulator,
    );
    pq_payment_fixture::check_state_domain(&genesis_hash_hex, shielded)?;
    append_shielded_state(&mut state_bytes, shielded);
    append_bridge_state(&mut state_bytes, bridge);
    Ok(state_bytes.finish())
}

/// Fallible encodings in the activated v2 ledger commitment. Keep validation
/// separate from the v3 hash so it cannot change the envelope preimage.
fn validate_engine_ledger_commitments(ledger: &LedgerState) -> io::Result<()> {
    assert_ledger_state_commitment_inventory_complete(ledger);
    let scan_beacons = || {
        let mut beacons = std::collections::BTreeSet::new();
        ledger
            .beacon_finality_states
            .iter()
            .all(|s| beacons.insert((&s.route_profile_hash, s.route_epoch)))
    };
    #[cfg(feature = "keyed-ledger")]
    let unique_beacons = ledger
        .beacon_finality_states
        .indexed_identities_unique()
        .unwrap_or_else(scan_beacons);
    #[cfg(not(feature = "keyed-ledger"))]
    let unique_beacons = scan_beacons();
    if !unique_beacons {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "duplicate beacon anchor key",
        ));
    }
    macro_rules! check_records {
        ($field:ident, $encoder:ident $(, $arg:expr)*) => {{
            #[cfg(feature = "keyed-ledger")]
            {
                use crate::keyed_ledger::validation::{check_rows, CheckedRows};
                static CHECKED: CheckedRows = std::sync::Mutex::new(Vec::new());
                check_rows(&CHECKED, &ledger.$field, encoding_key!($($arg),*), |record| {
                    record.$encoder($($arg),*).map(|_| ()).map_err(|error|
                        io::Error::new(io::ErrorKind::InvalidData, format!("{}: {error:?}", stringify!($field))))
                })?;
            }
            #[cfg(not(feature = "keyed-ledger"))]
            for record in ledger.$field.iter() {
                record.$encoder($($arg),*).map_err(|error| {
                    io::Error::new(io::ErrorKind::InvalidData, format!("{}: {error:?}", stringify!($field)))
                })?;
            }
        }};
    }
    #[cfg(feature = "keyed-ledger")]
    macro_rules! encoding_key {
        () => {
            None
        };
        ($version:expr) => {
            Some($version)
        };
    }
    check_records!(ethereum_arbitrum_finality_states, state_commitment_bytes);
    check_records!(fast_ingress_campaigns, state_commitment_bytes);
    check_records!(arc_finality_states, state_commitment_bytes);
    check_records!(external_lanes, state_commitment_bytes);
    check_records!(beacon_finality_states, state_commitment_bytes);
    check_records!(fast_lane_reserves, state_commitment_bytes);
    check_records!(fast_lane_deposit_receipts, state_commitment_bytes);
    check_records!(fast_lane_asset_rules, canonical_bytes);
    check_records!(fast_lane_holder_permits, state_commitment_bytes);
    check_records!(fastswap_policy_snapshots, state_commitment_bytes);
    check_records!(fastswap_committees, state_commitment_bytes);
    check_records!(fast_lane_prepare_fences, state_commitment_bytes);
    check_records!(fast_lane_checkpoint_anchors, state_commitment_bytes);
    let version = postfiat_types::FastPayRecoveryCommitmentVersion::for_committees(
        &ledger.fastpay_recovery_committees,
    )
    .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if let Some(policy) = &ledger.fastpay_recovery_policy {
        policy
            .state_commitment_bytes()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    }
    check_records!(fastpay_recovery_committees, state_commitment_bytes);
    check_records!(
        fastpay_recovery_reveals,
        state_commitment_bytes_for_version,
        version
    );
    check_records!(
        fastpay_version_fences,
        state_commitment_bytes_for_version,
        version
    );
    for route in ledger.solana_route.iter() {
        serde_json::to_writer(io::sink(), route)?;
    }
    serde_json::to_writer(io::sink(), &ledger.additional_solana_routes)?;
    macro_rules! check_serialized_rows {
        ($field:ident, $check:expr) => {{
            #[cfg(feature = "keyed-ledger")]
            {
                use crate::keyed_ledger::validation::{check_rows, CheckedRows};
                static CHECKED: CheckedRows = std::sync::Mutex::new(Vec::new());
                check_rows(&CHECKED, &ledger.$field, None, $check)?;
            }
            #[cfg(not(feature = "keyed-ledger"))]
            ledger.$field.iter().try_for_each($check)?;
        }};
    }
    fn json_row<T: serde::Serialize>(row: &T) -> io::Result<()> {
        serde_json::to_writer(io::sink(), row).map_err(Into::into)
    }
    check_serialized_rows!(yolo_target_registrations, json_row);
    check_serialized_rows!(yolo_target_receipts, json_row);
    check_serialized_rows!(pftl_uniswap_source_custody, json_row);
    check_serialized_rows!(vault_bridge_receipts, |row| {
        row.solana_deposit_evidence
            .as_ref()
            .map_or(Ok(()), json_row)
    });
    Ok(())
}

pub(super) fn legacy_nav_incomplete_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_nav_completeness(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        false,
        true,
        false,
        false,
    )
}

pub(super) fn legacy_nav_profile_sp1_uncommitted_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_nav_completeness(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        false,
        false,
        false,
    )
}

pub(super) fn legacy_vault_bridge_domainless_withdrawal_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_nav_completeness(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        true,
        false,
    )
}

pub(super) fn legacy_vault_bridge_deposit_attestation_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_nav_completeness(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        true,
    )
}

pub(super) fn legacy_vault_bridge_deposit_attestation_pre_orchard_supply_cap_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        true,
        false,
        false,
        true,
        false,
    )
}

pub(super) fn legacy_pre_age_release_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        false,
        true,
        true,
        true,
        true,
    )
}

pub(super) fn legacy_pre_age_release_finality_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        false,
        true,
        false,
        true,
        true,
    )
}

pub(super) fn bridge_verification_legacy_replay_allowed(
    governance: &GovernanceState,
    block_height: u64,
) -> bool {
    governance
        .bridge_verification_activation_height()
        .is_none_or(|activation_height| block_height < activation_height)
}

pub(super) fn archived_wan_devnet2_pre_age_release_state_root_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    const BLOCKS: &[(u64, &str)] = &[
        (
            66,
            "2657b1fcc26ec48d0c55e26d75abab784e287f5022d03f1c77eb54028538d4487dc472239346288cfd65a857b473e8b8",
        ),
        (
            67,
            "a4b2c426004698c46fd99a1dfe26fa6d41cd3c557cb13f0e4a2dea385e02e0b4a2a341e71cb7c4774d0a2b403ab82a01",
        ),
        (
            68,
            "3441a3554f92100dcce900e641129d540972fd0689f2935a37408f11d340e503a7fac9dad1518a3fdcd456938372f0b7",
        ),
    ];
    genesis.chain_id == "postfiat-wan-devnet-2"
        && BLOCKS.iter().any(|(height, batch_id)| {
            block.header.height == *height && block.header.batch_id == *batch_id
        })
}

pub(super) fn archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    const GENESIS_HASH: &str =
        "ce22ca8c932da0998b484483a09647138a30e0bf44408dd49a8d6d452787ad25521aff3ed334da07e150a7233a3e90a9";
    const FIRST_HEIGHT: u64 = 360;
    const LAST_HEIGHT: u64 = 915;
    const FIRST_BLOCK_HASH: &str =
        "312f80de94d1d10b2049bb78d02351fe9aa00dfac7a18821e873d580eee77a86069b8165f9727d6c835ec9da0a937cb4";
    const FIRST_BATCH_ID: &str =
        "ff1b6e01ca8f103dd4c53b4e3e065d6b12a2cd2b47cbd242ab29a67e0d9cc4d6be92cd1f19771bec893ccfa68704cc5a";
    const FIRST_STATE_ROOT: &str =
        "7550f3d1d6107eda17870d3dc328fcbc50072223c9be622e3fea875a5b63f65a301f9a872db6f5456f8fc8f1c72cc664";
    const FIRST_RECEIPT_IDS: [&str; 2] = [
        "489ad9aa1f0390e17e3c42ab0abe1814e2c06f168ac1bab953b99d2a539ab4ff97cb38bb4a67bcc0c94f5d094a8d2608",
        "3e9681402faecb913bc055bfea45f0d077e2ea645c70dde587e3c5a98d0dd1e1392553012f5edde301792359eb566e97",
    ];
    const LAST_BLOCK_HASH: &str =
        "2333396826284869daaf47d93de5f14641e6fe8b0ebbe74fc3f5b910b5df66d4d81ed35ff3f7d7b2b776dce39d596450";
    const LAST_BATCH_ID: &str =
        "62b0426750964de44b813982b5ef91c7484c533a42273d5cbf591e736e54e9b9b30bd1a8a21c645ee90cddb73b92a35c";
    const LAST_STATE_ROOT: &str =
        "b8a0aef3f17b50c422e7cccf270c809a722587fd6af0cbff17fdcba7dd5c72edf2ba36b6ee00d20467c6a9e29d2bbe5a";
    const LAST_RECEIPT_ID: &str =
        "dfa29877ab0dbdd616fdfc7ad38a69b474b1f621ae62fe1f40b062f15963b6a9a63853169eb231a05d21c8c69d753731";

    let height = block.header.height;
    genesis.chain_id == "postfiat-wan-devnet-2"
        && genesis_hash(genesis) == GENESIS_HASH
        && (FIRST_HEIGHT..=LAST_HEIGHT).contains(&height)
        && (height != FIRST_HEIGHT
            || (block.header.block_hash == FIRST_BLOCK_HASH
                && block.header.batch_id == FIRST_BATCH_ID
                && block.header.state_root == FIRST_STATE_ROOT
                && block
                    .receipt_ids
                    .iter()
                    .map(String::as_str)
                    .eq(FIRST_RECEIPT_IDS)))
        && (height != LAST_HEIGHT
            || (block.header.block_hash == LAST_BLOCK_HASH
                && block.header.batch_id == LAST_BATCH_ID
                && block.header.state_root == LAST_STATE_ROOT
                && block.receipt_ids.as_slice() == [LAST_RECEIPT_ID]))
}

pub(super) fn archived_wan_devnet2_pre_orchard_supply_cap_enforcement_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    const ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT: u64 = 906;
    const ACTIVATION_BLOCK_HASH: &str =
        "c3956e2d6d7285de4222632144f2d5038c5a7e83beb899b6234f8afc44255674cbb495f00ebc9559f4d78334bb41cbfd";
    const ACTIVATION_BATCH_ID: &str =
        "e57bd766ba843e9e30a908451874a50e3e9fd1e13e23830844808a105b54442a4cd50722a7ae29cdeb539ba42c1b0a94";
    const ACTIVATION_STATE_ROOT: &str =
        "d62ec7003ed36a90c767cbf6cf306184258104b5b0d2a72fe2bdb78f90e7f0c018042398cbfd319824ddb40d724d2cce";
    const ACTIVATION_RECEIPT_ID: &str =
        "60b6a5dc308b5665408336ff16d2b4f042112556e587394c517c59290cc871d93d29cb8429e617aa8c3e904eaeafa031";

    archived_wan_devnet2_legacy_non_nav_spread_supply_check_allowed(genesis, block)
        && (block.header.height < ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT
            || (block.header.height == ORCHARD_AWARE_BRIDGE_CLAIM_ACTIVATION_HEIGHT
                && block.header.block_hash == ACTIVATION_BLOCK_HASH
                && block.header.batch_id == ACTIVATION_BATCH_ID
                && block.header.state_root == ACTIVATION_STATE_ROOT
                && block.receipt_ids.as_slice() == [ACTIVATION_RECEIPT_ID]))
}

pub(super) fn legacy_non_nav_spread_supply_omitted_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        false,
        false,
        false,
        false,
        true,
    )
}

pub(super) fn legacy_pre_orchard_supply_cap_enforcement_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        false,
        false,
        false,
        true,
        false,
    )
}

pub(super) fn legacy_nav_incomplete_pre_orchard_supply_cap_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        false,
        true,
        false,
        false,
        false,
        false,
        true,
        false,
    )
}

pub(super) fn legacy_nav_asset_uncommitted_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    let mut legacy_ledger = ledger.clone();
    legacy_ledger.nav_assets.clear();
    replicated_state_root_with_nav_completeness(
        genesis,
        governance,
        &legacy_ledger,
        ordered_batches,
        shielded,
        bridge,
        true,
        true,
        false,
        false,
    )
}

pub(super) fn archived_wan_devnet_legacy_nav_asset_commitment_allowed(
    genesis: &Genesis,
    block: &BlockRecord,
) -> bool {
    crate::block_replay_wallet::is_historical_wan_devnet(genesis) && block.header.height <= 9
}

pub(super) fn replicated_state_root_with_nav_completeness(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
    commit_complete_nav_state: bool,
    commit_nav_profile_sp1_fields: bool,
    legacy_vault_bridge_domainless_withdrawal_packets: bool,
    legacy_vault_bridge_deposit_attestation_fields: bool,
) -> io::Result<String> {
    replicated_state_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        commit_complete_nav_state,
        commit_nav_profile_sp1_fields,
        legacy_vault_bridge_domainless_withdrawal_packets,
        legacy_vault_bridge_deposit_attestation_fields,
        false,
        false,
        true,
        true,
    )
}

fn replicated_state_root_with_options(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
    commit_complete_nav_state: bool,
    commit_nav_profile_sp1_fields: bool,
    legacy_vault_bridge_domainless_withdrawal_packets: bool,
    legacy_vault_bridge_deposit_attestation_fields: bool,
    pre_age_release_finality_commitments: bool,
    pre_age_release_campaign_commitments: bool,
    include_non_nav_spread_in_supply_check: bool,
    enforce_issued_asset_supply_caps: bool,
) -> io::Result<String> {
    let inner = replicated_inner_root_with_options(
        genesis,
        governance,
        ledger,
        ordered_batches,
        shielded,
        bridge,
        commit_complete_nav_state,
        commit_nav_profile_sp1_fields,
        legacy_vault_bridge_domainless_withdrawal_packets,
        legacy_vault_bridge_deposit_attestation_fields,
        pre_age_release_finality_commitments,
        pre_age_release_campaign_commitments,
        include_non_nav_spread_in_supply_check,
        enforce_issued_asset_supply_caps,
    )?;
    pq_post_root(
        genesis,
        &genesis_hash(genesis),
        governance,
        shielded,
        ordered_batches.len() as u64,
        inner,
    )
}

fn replicated_inner_root_with_options(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
    commit_complete_nav_state: bool,
    commit_nav_profile_sp1_fields: bool,
    legacy_vault_bridge_domainless_withdrawal_packets: bool,
    legacy_vault_bridge_deposit_attestation_fields: bool,
    pre_age_release_finality_commitments: bool,
    pre_age_release_campaign_commitments: bool,
    include_non_nav_spread_in_supply_check: bool,
    enforce_issued_asset_supply_caps: bool,
) -> io::Result<String> {
    assert_genesis_commitment_inventory_complete(genesis);
    if enforce_issued_asset_supply_caps {
        verify_global_issued_asset_supply_caps_with_non_nav_spread(
            ledger,
            shielded,
            include_non_nav_spread_in_supply_check,
        )?;
    } else {
        // Archive replay may hash a historically committed state from before
        // Orchard-inclusive cap enforcement. Inventory validation remains
        // mandatory; only the later cap invariant is omitted.
        validate_issued_supply_custody_inventory(ledger, shielded)?;
    }
    let state_height = u64::try_from(ordered_batches.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "state height overflow"))?;
    let commit_fastlane_state = genesis
        .replicated_state_v2_activation_height
        .or_else(|| governance.replicated_state_v2_activation_height())
        .is_some_and(|activation_height| state_height >= activation_height);
    let genesis_hash_hex = genesis_hash(genesis);
    let mut state_bytes = StreamingCanonicalHasher::new("postfiat.replicated_state.v1");
    append_canonical_str(&mut state_bytes, "chain_id", &genesis.chain_id);
    append_canonical_str(&mut state_bytes, "genesis_hash", &genesis_hash_hex);
    append_canonical_u32(
        &mut state_bytes,
        "protocol_version",
        genesis.protocol_version,
    );
    append_governance_state(&mut state_bytes, governance);
    append_ledger_state(
        &mut state_bytes,
        ledger,
        commit_complete_nav_state,
        commit_nav_profile_sp1_fields,
        legacy_vault_bridge_domainless_withdrawal_packets,
        legacy_vault_bridge_deposit_attestation_fields,
        commit_fastlane_state,
        pre_age_release_finality_commitments,
        pre_age_release_campaign_commitments,
    )?;
    append_string_list(&mut state_bytes, "ordered_batch", ordered_batches);
    pq_payment_fixture::check_state_domain(&genesis_hash_hex, shielded)?;
    append_shielded_state(&mut state_bytes, shielded);
    append_bridge_state(&mut state_bytes, bridge);
    Ok(state_bytes.finish())
}

/// Recompute the unwrapped commitment independently for checkpoint checks
/// and for diagnosing an omitted pricing wrapper during replay.
pub(super) fn replicated_inner_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered: &[String],
    history: Option<&postfiat_storage::OrderedHistoryCommitment>,
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    if let Some(history) = history {
        #[cfg(feature = "keyed-ledger")]
        if genesis.ledger_engine_activation_height.is_some() {
            let root = crate::keyed_ledger::wrapped_ledger_root(genesis, ledger)?;
            return ordered_history_inner_root(
                genesis,
                governance,
                ledger,
                history,
                shielded,
                bridge,
                Some(&root),
            );
        }
        return ordered_history_inner_root(
            genesis, governance, ledger, history, shielded, bridge, None,
        );
    }
    replicated_inner_root_with_options(
        genesis, governance, ledger, ordered, shielded, bridge, true, true, false, false, false,
        false, true, true,
    )
}

fn pq_post_root(
    genesis: &Genesis,
    hash: &str,
    governance: &GovernanceState,
    shielded: &ShieldedState,
    height: u64,
    inner: String,
) -> io::Result<String> {
    use postfiat_execution::pq_proof_quota::{
        advance_pq_pricing_for_accepted_block, recover_pq_pricing,
    };
    use postfiat_types::pq_proof_quota::PqBlockMeter;
    if !governance.pq_pricing_active_at(&genesis.chain_id, hash, genesis.protocol_version, height) {
        return Ok(inner);
    }
    let parent =
        recover_pq_pricing(genesis, hash, governance, shielded, height).map_err(invalid_data)?;
    let meter = PqBlockMeter {
        pq_verify_units: shielded
            .pq_pool_v1
            .as_ref()
            .map_or(0, |p| p.indexes.accepted_units(height)),
        ..Default::default()
    };
    advance_pq_pricing_for_accepted_block(
        parent.as_ref(),
        genesis,
        hash,
        governance,
        height,
        &meter,
        &inner,
    )
    .map(|(_, root)| root)
    .map_err(invalid_data)
}

pub(super) fn verify_global_issued_asset_supply_caps(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<()> {
    verify_global_issued_asset_supply_caps_with_non_nav_spread(ledger, shielded, true)
}

pub(super) fn verify_global_issued_asset_supply_caps_legacy_non_nav_spread_omitted(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<()> {
    verify_global_issued_asset_supply_caps_with_non_nav_spread(ledger, shielded, false)
}

fn verify_global_issued_asset_supply_caps_with_non_nav_spread(
    ledger: &LedgerState,
    shielded: &ShieldedState,
    include_non_nav_spread: bool,
) -> io::Result<()> {
    validate_issued_supply_custody_inventory(ledger, shielded)?;
    let shielded_by_asset = issued_shielded_reserves(shielded)?;
    for definition in &ledger.asset_definitions {
        let global_supply = if definition.asset_family_id.is_empty() {
            issued_asset_family_global_supply_after_inventory(
                ledger,
                &shielded_by_asset,
                &definition.asset_id,
                include_non_nav_spread,
            )?
        } else {
            issued_asset_global_supply_after_inventory(
                ledger,
                &shielded_by_asset,
                &definition.asset_id,
                include_non_nav_spread,
            )?
        };
        if definition
            .max_supply
            .is_some_and(|max_supply| global_supply > max_supply)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "issued asset supply cap exceeded for `{}`: global supply {} exceeds max_supply {}",
                    definition.asset_id,
                    global_supply,
                    definition.max_supply.expect("checked Some")
                ),
            ));
        }
        if let Some(nav_asset) = ledger.nav_asset(&definition.asset_id) {
            if nav_asset.finalized_epoch > 0 && global_supply > nav_asset.circulating_supply {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "issued asset supply exceeds finalized NAV circulating supply for `{}`: global supply {} exceeds finalized supply {}",
                        definition.asset_id, global_supply, nav_asset.circulating_supply
                    ),
                ));
            }
        }
    }
    Ok(())
}

/// Returns the complete live supply of one issued asset across every supported
/// custody lane, rejecting duplicate, unknown, or unsupported inventory.
///
/// This is public so invariant and recovery harnesses exercise the same
/// production boundary used by state commitment and supply-cap validation.
pub fn global_issued_asset_supply(
    ledger: &LedgerState,
    shielded: &ShieldedState,
    asset_id: &str,
) -> io::Result<u64> {
    validate_issued_supply_custody_inventory(ledger, shielded)?;
    if ledger.asset_definition(asset_id).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("missing issued asset `{asset_id}`"),
        ));
    }
    let shielded_by_asset = issued_shielded_reserves(shielded)?;
    let definition = ledger
        .asset_definition(asset_id)
        .expect("asset definition checked above");
    if definition.asset_family_id.is_empty() {
        issued_asset_family_global_supply_after_inventory(
            ledger,
            &shielded_by_asset,
            asset_id,
            true,
        )
    } else {
        issued_asset_global_supply_after_inventory(ledger, &shielded_by_asset, asset_id, true)
    }
}

fn issued_shielded_reserves(shielded: &ShieldedState) -> io::Result<BTreeMap<&str, u64>> {
    let mut reserves = BTreeMap::new();
    if let Some(pool) = &shielded.orchard {
        for balance in &pool.asset_orchard_balances {
            reserves.insert(balance.asset_id.as_str(), balance.live_total);
        }
    }
    if let Some(pool) = &shielded.pq_pool_v1 {
        for (id, state) in pool.issued_assets() {
            let total = reserves.entry(id).or_default();
            *total = total.checked_add(state.reserve).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "issued shielded reserve overflow",
                )
            })?;
        }
    }
    Ok(reserves)
}

fn issued_asset_family_global_supply_after_inventory(
    ledger: &LedgerState,
    shielded_by_asset: &BTreeMap<&str, u64>,
    asset_family_id: &str,
    include_non_nav_spread: bool,
) -> io::Result<u64> {
    let mut ids = vec![asset_family_id];
    ids.extend(
        ledger
            .asset_definitions
            .iter()
            .filter(|definition| definition.asset_family_id == asset_family_id)
            .map(|definition| definition.asset_id.as_str()),
    );
    ids.sort_unstable();
    ids.dedup();
    ids.into_iter().try_fold(0_u64, |total, asset_id| {
        total
            .checked_add(issued_asset_global_supply_after_inventory(
                ledger,
                shielded_by_asset,
                asset_id,
                include_non_nav_spread,
            )?)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "issued asset family global supply overflow",
                )
            })
    })
}

fn issued_asset_global_supply_after_inventory(
    ledger: &LedgerState,
    shielded_by_asset: &BTreeMap<&str, u64>,
    asset_id: &str,
    include_non_nav_spread: bool,
) -> io::Result<u64> {
    let supply = if include_non_nav_spread {
        issued_asset_supply(ledger, asset_id)
    } else {
        issued_asset_supply_legacy_non_nav_spread_omitted(ledger, asset_id)
    };
    let public_fastlane_external = supply.map_err(|(code, message)| {
        io::Error::new(io::ErrorKind::InvalidData, format!("{code}: {message}"))
    })?;
    let shielded_live = shielded_by_asset.get(asset_id).copied().unwrap_or(0);
    public_fastlane_external
        .checked_add(shielded_live)
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "issued asset supply overflow for `{asset_id}` across transparent, FastLane, external bridge, AssetOrchard and PQ custody"
                ),
            )
        })
}

fn validate_issued_supply_custody_inventory(
    ledger: &LedgerState,
    shielded: &ShieldedState,
) -> io::Result<()> {
    // Deliberately exhaustive. Any new replicated field must be classified as
    // live issued custody or explicit non-custody before this code compiles.
    let LedgerState {
        everyday_retirement_height: _,
        account_parameters: _,
        everyday_key_owners: _,
        scheduled_lane_control: _,
        accounts: _,
        asset_definitions,
        trustlines,
        escrows,
        nfts: _,
        nfts_by_id: _,
        used_nft_serials: _,
        nft_collection_policies: _,
        asset_bridge_holds,
        revoked_fast_lane_holder_permits: _,
        offers,
        nav_assets: _,
        nav_cutoff: _,
        nav_flow: _,
        nav_ancestors: _,
        nav_reserve_packets: _,
        nav_redemptions: _,
        nav_proof_profiles: _,
        yolo_target_registrations: _,
        yolo_target_receipts: _,
        nav_attestors: _,
        market_ops_policies: _,
        market_ops_envelopes: _,
        fx_fix_states: _,
        fx_fix_reservations: _,
        vault_bridge_receipts: _,
        vault_bridge_bucket_states: _,
        vault_bridge_allocations: _,
        vault_bridge_redemptions: _,
        vault_bridge_deposits: _,
        collected_private_fees,
        pftl_uniswap_source_custody,
        pftl_uniswap_routes,
        pftl_uniswap_receipts: _,
        owned_objects,
        fastpay_recovery_policy: _,
        fastpay_recovery_committees: _,
        fastpay_recovery_reveals: _,
        fastpay_version_fences: _,
        fastpay_mint_version: _,
        fast_lane_reserves,
        fast_lane_deposit_receipts: _,
        redeemed_fast_lane_exit_claims: _,
        fast_lane_asset_rules: _,
        fast_lane_holder_permits: _,
        fastswap_policy_snapshots: _,
        fastswap_committees: _,
        fast_lane_prepare_fences: _,
        fast_lane_checkpoint_anchors: _,
        fastswap_activation_height: _,
        ethereum_arbitrum_finality_states: _,
        fast_ingress_campaigns: _,
        arc_finality_states: _,
        external_lanes: _,
        beacon_finality_states: _,
        solana_route: _,
        additional_solana_routes: _,
    } = ledger;
    let ShieldedState {
        pq_pool_v1,
        pq_fixture: _,
        next_note_position: _,
        notes: _,
        nullifiers: _,
        turnstile_events: _,
        orchard,
    } = shielded;

    let mut definition_ids = BTreeSet::new();
    for definition in asset_definitions {
        if !definition_ids.insert(definition.asset_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate issued asset definition `{}`",
                    definition.asset_id
                ),
            ));
        }
    }
    let known = |asset_id: &str| definition_ids.contains(asset_id);

    if let Some(pool) = pq_pool_v1 {
        for (id, _) in pool.issued_assets() {
            if ledger
                .asset_definition(id)
                .is_none_or(|asset| asset.source_series_id != id)
            {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("PQ reserve references unknown source series `{id}`"),
                ));
            }
        }
    }

    let mut trustline_keys = std::collections::BTreeSet::new();
    for line in trustlines {
        if !known(&line.asset_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "trustline references unknown issued asset `{}`",
                    line.asset_id
                ),
            ));
        }
        if !trustline_keys.insert((line.account.as_str(), line.asset_id.as_str())) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate issued trustline for account `{}` and asset `{}`",
                    line.account, line.asset_id
                ),
            ));
        }
    }

    let mut escrow_ids = BTreeSet::new();
    for escrow in escrows {
        if !escrow_ids.insert(escrow.escrow_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate escrow `{}` in issued custody inventory",
                    escrow.escrow_id
                ),
            ));
        }
        if escrow.asset_id != postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID
            && !known(&escrow.asset_id)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "escrow references unknown issued asset `{}`",
                    escrow.asset_id
                ),
            ));
        }
    }

    let mut offer_ids = BTreeSet::new();
    for offer in offers {
        if !offer_ids.insert(offer.offer_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate offer `{}` in issued custody inventory",
                    offer.offer_id
                ),
            ));
        }
        for asset_id in [&offer.taker_gets_asset_id, &offer.taker_pays_asset_id] {
            if asset_id != postfiat_execution::NATIVE_PFT_ESCROW_ASSET_ID && !known(asset_id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("offer references unknown issued asset `{asset_id}`"),
                ));
            }
        }
    }

    let mut object_keys = BTreeSet::new();
    for object in owned_objects {
        if !object_keys.insert((object.id.as_str(), object.version)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate owned object `{}` in issued custody inventory",
                    object.id
                ),
            ));
        }
        if object.asset != postfiat_execution::OWNED_NATIVE_ASSET
            && !(cfg!(feature = "new-devnet-accounts")
                && ledger.everyday_key_owners.is_some()
                && known(&object.asset)
                && object.value != 0
                && object.version != 0
                && object
                    .owner_address
                    .as_deref()
                    .is_some_and(postfiat_types::root_accounts::RootAddress::is_canonical))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "unsupported issued owned-object custody for object `{}` asset `{}`",
                    object.id, object.asset
                ),
            ));
        }
    }

    let mut reserve_assets = BTreeSet::new();
    for reserve in fast_lane_reserves {
        if !reserve_assets.insert(reserve.asset_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "duplicate FastLane reserve for asset `{}`",
                    bytes_to_hex(&reserve.asset_id.0)
                ),
            ));
        }
        if reserve.asset_id != postfiat_types::FastAssetIdV1::native_pft() {
            let asset_id = bytes_to_hex(&reserve.asset_id.0);
            if !known(&asset_id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("FastLane reserve references unknown issued asset `{asset_id}`"),
                ));
            }
        }
    }

    for (id, amount) in collected_private_fees {
        if *amount == 0 || id != postfiat_types::PQ_REHEARSAL_ISSUE || !known(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid PQ collected private fees",
            ));
        }
    }
    for row in pftl_uniswap_source_custody {
        if !known(&row.asset_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "source custody references an unknown issued asset",
            ));
        }
    }
    let mut route_ids = BTreeSet::new();
    for route in pftl_uniswap_routes {
        if !route_ids.insert(route.route_id.as_str()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("duplicate PFTL-Uniswap route `{}`", route.route_id),
            ));
        }
        if !known(&route.native_nav_asset_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "PFTL-Uniswap route references unknown issued asset `{}`",
                    route.native_nav_asset_id
                ),
            ));
        }
    }

    for hold in asset_bridge_holds.values() {
        if !known(&hold.asset_id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "asset bridge hold references unknown issued asset `{}`",
                    hold.asset_id
                ),
            ));
        }
    }

    if let Some(pool) = orchard {
        let mut orchard_assets = BTreeSet::new();
        for balance in &pool.asset_orchard_balances {
            if !known(&balance.asset_id) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "AssetOrchard balance references unknown issued asset `{}`",
                        balance.asset_id
                    ),
                ));
            }
            if !orchard_assets.insert(balance.asset_id.as_str()) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "duplicate AssetOrchard balance for issued asset `{}`",
                        balance.asset_id
                    ),
                ));
            }
        }
    }
    Ok(())
}

pub(super) fn legacy_json_replicated_state_root(
    genesis: &Genesis,
    governance: &GovernanceState,
    ledger: &LedgerState,
    ordered_batches: &[String],
    shielded: &ShieldedState,
    bridge: &BridgeState,
) -> io::Result<String> {
    let genesis_hash_hex = genesis_hash(genesis);
    pq_payment_fixture::check_state_domain(&genesis_hash_hex, shielded)?;
    if shielded.pq_fixture.is_some() || shielded.pq_pool_v1.is_some() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "legacy state root cannot commit the PQ fixture",
        ));
    }
    let legacy_governance = LegacyJsonGovernanceState {
        active_validator_count: governance.active_validator_count,
        active_validators: governance.active_validators.as_slice(),
        crypto_policy_version: governance.crypto_policy_version,
        bridge_witness_epoch: governance.bridge_witness_epoch,
        validator_registry_updates: governance.validator_registry_updates.as_slice(),
        amendment_activation_records: governance.amendment_activation_records.as_slice(),
        amendment_supersession_records: governance.amendment_supersession_records.as_slice(),
        amendment_rollback_records: governance.amendment_rollback_records.as_slice(),
        amendments: governance.amendments.as_slice(),
    };
    let legacy_ledger = LegacyJsonLedgerState {
        accounts: ledger.accounts.as_slice(),
    };
    let legacy_shielded = LegacyJsonShieldedState {
        notes: shielded.notes.as_slice(),
        nullifiers: shielded.nullifiers.as_slice(),
        turnstile_events: shielded.turnstile_events.as_slice(),
    };
    let state_bytes = serde_json::to_vec(&(
        genesis.chain_id.as_str(),
        genesis_hash_hex.as_str(),
        genesis.protocol_version,
        legacy_governance,
        legacy_ledger,
        ordered_batches,
        legacy_shielded,
        bridge,
    ))
    .map_err(invalid_data)?;
    Ok(hash_hex("postfiat.replicated_state.v1", &state_bytes))
}

#[derive(Serialize)]
pub(super) struct LegacyJsonGovernanceState<'a> {
    pub(super) active_validator_count: u32,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub(super) active_validators: &'a [String],
    pub(super) crypto_policy_version: u32,
    pub(super) bridge_witness_epoch: u32,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub(super) validator_registry_updates: &'a [ValidatorRegistryUpdateRecord],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub(super) amendment_activation_records: &'a [GovernanceAmendmentActivationRecord],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub(super) amendment_supersession_records: &'a [GovernanceAmendmentSupersessionRecord],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    pub(super) amendment_rollback_records: &'a [GovernanceAmendmentRollbackRecord],
    pub(super) amendments: &'a [GovernanceAmendment],
}

#[derive(Serialize)]
pub(super) struct LegacyJsonLedgerState<'a> {
    pub(super) accounts: &'a [Account],
}

#[derive(Serialize)]
pub(super) struct LegacyJsonShieldedState<'a> {
    pub(super) notes: &'a [ShieldedNote],
    pub(super) nullifiers: &'a [String],
    pub(super) turnstile_events: &'a [TurnstileEvent],
}

pub(super) fn append_governance_state(
    bytes: &mut impl CanonicalSink,
    governance: &GovernanceState,
) {
    if let Some(schedule) = &governance.scheduled_lane_control {
        append_canonical_str(
            bytes,
            "governance.fastlane_control_schedule",
            &serde_json::to_string(schedule).expect("typed lane schedule"),
        );
    }
    if let Some(p) = &governance.account_parameters {
        append_canonical_u64(bytes, "governance.successor.nonce", p.nonce);
        append_canonical_u64(
            bytes,
            "governance.successor.effective_height",
            p.successor.effective_height,
        );
        append_canonical_str(bytes, "governance.successor.scheme", &p.successor.scheme);
    }
    if let Some(height) = governance.everyday_retirement_height {
        append_canonical_u64(bytes, "governance.everyday.retirement", height);
    }
    if governance.account_governance_nonce != 0 {
        append_canonical_u64(
            bytes,
            "governance.account.nonce",
            governance.account_governance_nonce,
        );
    }
    if let Some(roster) = &governance.account_governance_roster {
        append_canonical_u32(
            bytes,
            "governance.account.threshold",
            u32::from(roster.threshold),
        );
        append_canonical_usize(bytes, "governance.account.members", roster.members.len());
        for member in &roster.members {
            append_canonical_str(bytes, "governance.account.member", &member.id);
            append_canonical_str(bytes, "governance.account.key", &member.public_key_hex);
        }
    }
    if let Some(row) = &governance.scheduled_account_roster {
        append_canonical_u64(bytes, "governance.account.pending.nonce", row.nonce);
        append_canonical_u64(bytes, "governance.account.pending.height", row.height);
        append_canonical_u32(
            bytes,
            "governance.account.pending.threshold",
            u32::from(row.roster.threshold),
        );
        append_canonical_usize(
            bytes,
            "governance.account.pending.members",
            row.roster.members.len(),
        );
        for member in &row.roster.members {
            append_canonical_str(bytes, "governance.account.pending.member", &member.id);
            append_canonical_str(
                bytes,
                "governance.account.pending.key",
                &member.public_key_hex,
            );
        }
    }
    if let Some(c) = &governance.policy_cutover {
        append_canonical_bytes_commitment(
            bytes,
            "policy_cutover.v2",
            &serde_json::to_vec(c).expect("cutover serializes"),
        );
    }
    if let Some(history) = &governance.decision_history_v1 {
        append_canonical_bytes_commitment(
            bytes,
            "validator_decisions.v1",
            &serde_json::to_vec(history).expect("validator decisions serialize"),
        );
    }
    if governance.profile_governance_nonce != 0 {
        append_canonical_bytes_commitment(
            bytes,
            "profile_governance_nonce.v2",
            &governance.profile_governance_nonce.to_be_bytes(),
        );
    }
    if !governance.validator_changes.is_empty() {
        let history =
            serde_json::to_vec(&governance.validator_changes).expect("validator changes serialize");
        append_canonical_bytes_commitment(bytes, "validator_changes.v2", &history);
    }
    assert_governance_state_commitment_inventory_complete(governance);
    append_canonical_u32(
        bytes,
        "governance.active_validator_count",
        governance.active_validator_count,
    );
    append_string_list(
        bytes,
        "governance.active_validator",
        &governance.active_validators,
    );
    append_canonical_u32(
        bytes,
        "governance.crypto_policy_version",
        governance.crypto_policy_version,
    );
    append_canonical_u32(
        bytes,
        "governance.bridge_witness_epoch",
        governance.bridge_witness_epoch,
    );
    if governance.authority_mode != 0 {
        append_canonical_u32(
            bytes,
            "governance.authority_mode",
            governance.authority_mode,
        );
    }
    if governance.orchard_pool_paused {
        append_canonical_u32(bytes, "governance.orchard_pool_paused", 1);
    }
    if governance.atomic_swap_paused {
        append_canonical_u32(bytes, "governance.atomic_swap_paused", 1);
    }
    append_canonical_usize(
        bytes,
        "governance.validator_registry_update_count",
        governance.validator_registry_updates.len(),
    );
    for record in &governance.validator_registry_updates {
        append_validator_registry_update_record(
            bytes,
            "governance.validator_registry_update",
            record,
        );
    }
    if !governance.cobalt_authority_transitions.is_empty() {
        append_canonical_usize(
            bytes,
            "governance.cobalt_authority_transition_count",
            governance.cobalt_authority_transitions.len(),
        );
        for transition in &governance.cobalt_authority_transitions {
            append_cobalt_authority_transition(
                bytes,
                "governance.cobalt_authority_transition",
                transition,
            );
        }
    }
    append_canonical_usize(
        bytes,
        "governance.activation_record_count",
        governance.amendment_activation_records.len(),
    );
    for record in &governance.amendment_activation_records {
        append_governance_activation_record(bytes, "governance.activation_record", record);
    }
    append_canonical_usize(
        bytes,
        "governance.supersession_record_count",
        governance.amendment_supersession_records.len(),
    );
    for record in &governance.amendment_supersession_records {
        append_governance_supersession_record(bytes, "governance.supersession_record", record);
    }
    append_canonical_usize(
        bytes,
        "governance.rollback_record_count",
        governance.amendment_rollback_records.len(),
    );
    for record in &governance.amendment_rollback_records {
        append_governance_rollback_record(bytes, "governance.rollback_record", record);
    }
    if !governance.governance_agent_dry_run_records.is_empty() {
        append_canonical_usize(
            bytes,
            "governance.agent_dry_run_record_count",
            governance.governance_agent_dry_run_records.len(),
        );
        for record in &governance.governance_agent_dry_run_records {
            append_governance_agent_dry_run_record(
                bytes,
                "governance.agent_dry_run_record",
                record,
            );
        }
    }
    if !governance.vault_bridge_route_profiles.is_empty() {
        let mut profiles = governance
            .vault_bridge_route_profiles
            .iter()
            .collect::<Vec<_>>();
        profiles.sort_by(|left, right| {
            left.profile
                .asset_id
                .cmp(&right.profile.asset_id)
                .then(left.profile.route_epoch.cmp(&right.profile.route_epoch))
                .then(left.profile_hash.cmp(&right.profile_hash))
        });
        append_canonical_usize(
            bytes,
            "governance.vault_bridge_route_profile_count",
            profiles.len(),
        );
        for record in profiles {
            append_vault_bridge_route_profile_record(
                bytes,
                "governance.vault_bridge_route_profile",
                record,
            );
        }
    }
    if !governance.storage_commitment_activations.is_empty() {
        append_canonical_usize(
            bytes,
            "governance.storage_commitment_activation_count",
            governance.storage_commitment_activations.len(),
        );
        for record in &governance.storage_commitment_activations {
            append_storage_commitment_activation_record(
                bytes,
                "governance.storage_commitment_activation",
                record,
            );
        }
    }
    if !governance.storage_commitment_cancellations.is_empty() {
        append_canonical_usize(
            bytes,
            "governance.storage_commitment_cancellation_count",
            governance.storage_commitment_cancellations.len(),
        );
        for record in &governance.storage_commitment_cancellations {
            append_storage_commitment_cancellation_record(
                bytes,
                "governance.storage_commitment_cancellation",
                record,
            );
        }
    }
    append_canonical_usize(
        bytes,
        "governance.amendment_count",
        governance.amendments.len(),
    );
    for amendment in &governance.amendments {
        append_governance_amendment(bytes, "governance.amendment", amendment);
    }
}

pub(super) fn append_ledger_state(
    bytes: &mut impl CanonicalSink,
    ledger: &LedgerState,
    commit_complete_nav_state: bool,
    commit_nav_profile_sp1_fields: bool,
    legacy_vault_bridge_domainless_withdrawal_packets: bool,
    legacy_vault_bridge_deposit_attestation_fields: bool,
    commit_fastlane_state: bool,
    pre_age_release_finality_commitments: bool,
    pre_age_release_campaign_commitments: bool,
) -> io::Result<()> {
    assert_ledger_state_commitment_inventory_complete(ledger);
    if let Some(version) = ledger.fastpay_mint_version {
        append_canonical_u64(bytes, "ledger.fastpay_mint_version", version);
    }
    if let Some(schedule) = &ledger.scheduled_lane_control {
        append_canonical_str(
            bytes,
            "ledger.fastlane_control_schedule",
            &serde_json::to_string(schedule).map_err(invalid_data)?,
        );
    }
    if let Some(p) = &ledger.account_parameters {
        append_canonical_u64(bytes, "ledger.successor.nonce", p.nonce);
        append_canonical_u64(
            bytes,
            "ledger.successor.effective_height",
            p.successor.effective_height,
        );
        append_canonical_str(bytes, "ledger.successor.scheme", &p.successor.scheme);
    }
    if let Some(height) = ledger.everyday_retirement_height {
        append_canonical_u64(bytes, "ledger.everyday.retirement", height);
    }
    if let Some(owners) = &ledger.everyday_key_owners {
        append_canonical_usize(bytes, "ledger.everyday_key_count", owners.len());
        for (fingerprint, owner) in owners {
            append_canonical_str(bytes, "ledger.everyday_key", fingerprint);
            append_canonical_str(bytes, "ledger.everyday_owner", &owner.owner);
            append_canonical_u64(bytes, "ledger.everyday_epoch", owner.epoch);
        }
    }
    append_canonical_usize(bytes, "ledger.account_count", ledger.accounts.len());
    for_each_sorted(
        &ledger.accounts,
        |left, right| left.address.cmp(&right.address),
        |account| append_account(bytes, "ledger.account", account),
    );

    append_canonical_usize(bytes, "ledger.asset_count", ledger.asset_definitions.len());
    for_each_sorted(
        &ledger.asset_definitions,
        |left, right| left.asset_id.cmp(&right.asset_id),
        |asset| append_asset_definition(bytes, "ledger.asset", asset),
    );

    append_canonical_usize(bytes, "ledger.trustline_count", ledger.trustlines.len());
    for_each_sorted(
        &ledger.trustlines,
        |left, right| left.trustline_id.cmp(&right.trustline_id),
        |trustline| append_trustline(bytes, "ledger.trustline", trustline),
    );

    append_canonical_usize(bytes, "ledger.escrow_count", ledger.escrows.len());
    for_each_sorted(
        &ledger.escrows,
        |left, right| left.escrow_id.cmp(&right.escrow_id),
        |escrow| append_escrow(bytes, "ledger.escrow", escrow),
    );

    append_canonical_usize(bytes, "ledger.nft_count", ledger.nfts.len());
    for_each_sorted(
        &ledger.nfts,
        |left, right| left.nft_id.cmp(&right.nft_id),
        |nft| append_nft(bytes, "ledger.nft", nft),
    );

    append_canonical_usize(bytes, "ledger.offer_count", ledger.offers.len());
    for_each_sorted(
        &ledger.offers,
        |left, right| left.offer_id.cmp(&right.offer_id),
        |offer| append_offer(bytes, "ledger.offer", offer),
    );

    append_canonical_usize(bytes, "ledger.nav_asset_count", ledger.nav_assets.len());
    for_each_sorted(
        &ledger.nav_assets,
        |left, right| left.asset_id.cmp(&right.asset_id),
        |nav_asset| {
            append_nav_tracked_asset(bytes, "ledger.nav_asset", nav_asset);
            if let Some(id) = &nav_asset.active_cutoff_snapshot_id {
                append_canonical_str(bytes, "ledger.nav_asset.active_cutoff_snapshot_id", id);
                append_canonical_u64(
                    bytes,
                    "ledger.nav_asset.finalized_at_height",
                    nav_asset.finalized_at_height,
                );
            }
        },
    );

    let mut nav_reserve_packets = ledger.nav_reserve_packets.iter().collect::<Vec<_>>();
    nav_reserve_packets.sort_by(|left, right| left.packet_id.cmp(&right.packet_id));
    append_canonical_usize(
        bytes,
        "ledger.nav_reserve_packet_count",
        nav_reserve_packets.len(),
    );
    for packet in nav_reserve_packets {
        append_nav_reserve_packet(
            bytes,
            "ledger.nav_reserve_packet",
            packet,
            commit_complete_nav_state,
        );
        if let Some(id) = &packet.cutoff_snapshot_id {
            append_canonical_str(bytes, "ledger.nav_reserve_packet.cutoff_snapshot_id", id);
        }
    }

    for (id, record) in ledger.nav_cutoff.iter() {
        append_canonical_str(bytes, "ledger.nav_cutoff.packet_id", id);
        append_canonical_bytes_commitment(
            bytes,
            "ledger.nav_cutoff",
            &serde_json::to_vec(record).expect("NAV snapshot"),
        );
    }
    for (height, view) in ledger.nav_ancestors.iter() {
        append_canonical_str(bytes, "ledger.nav_cutoff.height", height);
        append_canonical_bytes_commitment(
            bytes,
            "ledger.nav_cutoff.ancestor",
            &serde_json::to_vec(view).expect("NAV ancestor"),
        );
    }
    for (asset, state) in ledger.nav_flow.iter() {
        append_canonical_str(bytes, "ledger.nav_flow.asset_id", asset);
        append_canonical_bytes_commitment(
            bytes,
            "ledger.nav_flow",
            &serde_json::to_vec(state).expect("NAV counters"),
        );
    }
    let mut nav_redemptions = ledger.nav_redemptions.iter().collect::<Vec<_>>();
    nav_redemptions.sort_by(|left, right| left.redemption_id.cmp(&right.redemption_id));
    append_canonical_usize(bytes, "ledger.nav_redemption_count", nav_redemptions.len());
    for redemption in nav_redemptions {
        append_nav_redemption(bytes, "ledger.nav_redemption", redemption);
    }

    // These domains are impossible before explicit YOLO feature activation.
    // Empty vectors append nothing, preserving every historical empty-state root.
    if !ledger.yolo_target_registrations.is_empty() {
        let mut rows = ledger.yolo_target_registrations.iter().collect::<Vec<_>>();
        rows.sort_by(|a, b| a.registration_id.cmp(&b.registration_id));
        append_canonical_usize(bytes, "ledger.yolo_target_registration_count", rows.len());
        for row in rows {
            let encoded = serde_json::to_vec(row).expect("YOLO registration serialization");
            append_canonical_bytes_commitment(bytes, "ledger.yolo_target_registration", &encoded);
        }
    }
    if !ledger.yolo_target_receipts.is_empty() {
        let mut rows = ledger.yolo_target_receipts.iter().collect::<Vec<_>>();
        rows.sort_by(|a, b| a.registration_id.cmp(&b.registration_id));
        append_canonical_usize(bytes, "ledger.yolo_target_receipt_count", rows.len());
        for row in rows {
            let encoded = serde_json::to_vec(row).expect("YOLO receipt serialization");
            append_canonical_bytes_commitment(bytes, "ledger.yolo_target_receipt", &encoded);
        }
    }

    if commit_complete_nav_state && !ledger.nav_proof_profiles.is_empty() {
        let mut nav_proof_profiles = ledger.nav_proof_profiles.iter().collect::<Vec<_>>();
        nav_proof_profiles.sort_by(|left, right| left.profile_id.cmp(&right.profile_id));
        append_canonical_usize(
            bytes,
            "ledger.nav_proof_profile_count",
            nav_proof_profiles.len(),
        );
        for profile in nav_proof_profiles {
            append_nav_proof_profile(
                bytes,
                "ledger.nav_proof_profile",
                profile,
                commit_nav_profile_sp1_fields,
            );
        }
    }

    if commit_complete_nav_state && !ledger.nav_attestors.is_empty() {
        let mut nav_attestors = ledger.nav_attestors.iter().collect::<Vec<_>>();
        nav_attestors.sort_by(|left, right| left.address.cmp(&right.address));
        append_canonical_usize(bytes, "ledger.nav_attestor_count", nav_attestors.len());
        for attestor in nav_attestors {
            append_nav_attestor(bytes, "ledger.nav_attestor", attestor);
        }
    }

    if commit_complete_nav_state && !ledger.market_ops_policies.is_empty() {
        let mut market_ops_policies = ledger.market_ops_policies.iter().collect::<Vec<_>>();
        market_ops_policies.sort_by(|left, right| {
            left.program_id
                .cmp(&right.program_id)
                .then(left.policy_hash.cmp(&right.policy_hash))
                .then(left.parameter_hash.cmp(&right.parameter_hash))
                .then(left.venue_id.cmp(&right.venue_id))
                .then(left.pool_config_hash.cmp(&right.pool_config_hash))
                .then(left.hook_code_hash.cmp(&right.hook_code_hash))
                .then(left.activation_epoch.cmp(&right.activation_epoch))
        });
        append_canonical_usize(
            bytes,
            "ledger.market_ops_policy_count",
            market_ops_policies.len(),
        );
        for policy in market_ops_policies {
            append_market_ops_policy(bytes, "ledger.market_ops_policy", policy);
        }
    }

    if commit_complete_nav_state && !ledger.market_ops_envelopes.is_empty() {
        let mut market_ops_envelopes = ledger.market_ops_envelopes.iter().collect::<Vec<_>>();
        market_ops_envelopes.sort_by(|left, right| {
            left.asset_id
                .cmp(&right.asset_id)
                .then(left.epoch.cmp(&right.epoch))
                .then(left.envelope_hash.cmp(&right.envelope_hash))
        });
        append_canonical_usize(
            bytes,
            "ledger.market_ops_envelope_count",
            market_ops_envelopes.len(),
        );
        for record in market_ops_envelopes {
            append_finalized_market_ops_envelope(bytes, "ledger.market_ops_envelope", record);
        }
    }

    if commit_complete_nav_state && !ledger.fx_fix_states.is_empty() {
        let mut states = ledger.fx_fix_states.iter().collect::<Vec<_>>();
        states.sort_by(|left, right| left.packet.packet_hash.cmp(&right.packet.packet_hash));
        append_canonical_usize(bytes, "ledger.fx_fix_state_count", states.len());
        for state in states {
            append_fx_fix_state(bytes, "ledger.fx_fix_state", state);
        }
    }

    if commit_complete_nav_state && !ledger.fx_fix_reservations.is_empty() {
        let mut reservations = ledger.fx_fix_reservations.iter().collect::<Vec<_>>();
        reservations.sort_by(|left, right| left.reservation_id.cmp(&right.reservation_id));
        append_canonical_usize(bytes, "ledger.fx_fix_reservation_count", reservations.len());
        for reservation in reservations {
            append_fx_fix_reservation(bytes, "ledger.fx_fix_reservation", reservation);
        }
    }

    if commit_complete_nav_state && !ledger.vault_bridge_receipts.is_empty() {
        let mut vault_bridge_receipts = ledger.vault_bridge_receipts.iter().collect::<Vec<_>>();
        vault_bridge_receipts.sort_by(|left, right| left.receipt_id.cmp(&right.receipt_id));
        append_canonical_usize(
            bytes,
            "ledger.vault_bridge_receipt_count",
            vault_bridge_receipts.len(),
        );
        for receipt in vault_bridge_receipts {
            append_vault_bridge_receipt(bytes, "ledger.vault_bridge_receipt", receipt);
        }
    }

    if commit_complete_nav_state && !ledger.vault_bridge_deposits.is_empty() {
        let mut vault_bridge_deposits = ledger.vault_bridge_deposits.iter().collect::<Vec<_>>();
        vault_bridge_deposits.sort_by(|left, right| {
            left.asset_id
                .cmp(&right.asset_id)
                .then(left.evidence_root.cmp(&right.evidence_root))
        });
        append_canonical_usize(
            bytes,
            "ledger.vault_bridge_deposit_count",
            vault_bridge_deposits.len(),
        );
        for record in vault_bridge_deposits {
            append_vault_bridge_deposit_record(
                bytes,
                "ledger.vault_bridge_deposit",
                record,
                legacy_vault_bridge_deposit_attestation_fields,
            );
        }
    }

    if commit_complete_nav_state && !ledger.vault_bridge_bucket_states.is_empty() {
        let mut vault_bridge_buckets = ledger.vault_bridge_bucket_states.iter().collect::<Vec<_>>();
        vault_bridge_buckets.sort_by(|left, right| {
            left.asset_id
                .cmp(&right.asset_id)
                .then(left.bucket_id.cmp(&right.bucket_id))
        });
        append_canonical_usize(
            bytes,
            "ledger.vault_bridge_bucket_count",
            vault_bridge_buckets.len(),
        );
        for bucket in vault_bridge_buckets {
            append_vault_bridge_bucket(bytes, "ledger.vault_bridge_bucket", bucket);
        }
    }

    if commit_complete_nav_state && !ledger.vault_bridge_allocations.is_empty() {
        let mut vault_bridge_allocations =
            ledger.vault_bridge_allocations.iter().collect::<Vec<_>>();
        vault_bridge_allocations
            .sort_by(|left, right| left.allocation_id.cmp(&right.allocation_id));
        append_canonical_usize(
            bytes,
            "ledger.vault_bridge_allocation_count",
            vault_bridge_allocations.len(),
        );
        for allocation in vault_bridge_allocations {
            append_vault_bridge_allocation(bytes, "ledger.vault_bridge_allocation", allocation);
        }
    }

    if commit_complete_nav_state && !ledger.vault_bridge_redemptions.is_empty() {
        let mut vault_bridge_redemptions =
            ledger.vault_bridge_redemptions.iter().collect::<Vec<_>>();
        vault_bridge_redemptions
            .sort_by(|left, right| left.redemption_id.cmp(&right.redemption_id));
        append_canonical_usize(
            bytes,
            "ledger.vault_bridge_redemption_count",
            vault_bridge_redemptions.len(),
        );
        for redemption in vault_bridge_redemptions {
            append_vault_bridge_redemption(
                bytes,
                "ledger.vault_bridge_redemption",
                redemption,
                legacy_vault_bridge_domainless_withdrawal_packets,
            );
        }
    }

    for (series, balance) in &ledger.collected_private_fees {
        append_canonical_str(bytes, "ledger.pq_fee_asset", series);
        append_canonical_u64(bytes, "ledger.pq_collected_fees", *balance);
    }
    if !ledger.pftl_uniswap_source_custody.is_empty() {
        let mut rows = ledger
            .pftl_uniswap_source_custody
            .iter()
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| (&a.route_id, &a.asset_id).cmp(&(&b.route_id, &b.asset_id)));
        append_canonical_usize(bytes, "ledger.pftl_source_custody_count", rows.len());
        for row in rows {
            append_canonical_bytes_commitment(
                bytes,
                "ledger.pftl_source_custody",
                &serde_json::to_vec(row).expect("source custody is serializable"),
            );
        }
    }
    if commit_complete_nav_state && !ledger.pftl_uniswap_routes.is_empty() {
        let mut pftl_uniswap_routes = ledger.pftl_uniswap_routes.iter().collect::<Vec<_>>();
        pftl_uniswap_routes.sort_by(|left, right| left.route_id.cmp(&right.route_id));
        append_canonical_usize(
            bytes,
            "ledger.pftl_uniswap_route_count",
            pftl_uniswap_routes.len(),
        );
        for route in pftl_uniswap_routes {
            append_pftl_uniswap_route(bytes, "ledger.pftl_uniswap_route", route);
        }
    }

    // Commit only the historical rows. The refund indexes and block-end
    // change points are derived from these and never enter the preimage.
    if commit_complete_nav_state && !ledger.pftl_uniswap_receipts.is_empty() {
        let mut pftl_uniswap_receipts = ledger.pftl_uniswap_receipts.iter().collect::<Vec<_>>();
        pftl_uniswap_receipts.sort_by(|left, right| left.receipt_hash.cmp(&right.receipt_hash));
        append_canonical_usize(
            bytes,
            "ledger.pftl_uniswap_receipt_count",
            pftl_uniswap_receipts.len(),
        );
        for receipt in pftl_uniswap_receipts {
            append_pftl_uniswap_receipt(bytes, "ledger.pftl_uniswap_receipt", receipt);
        }
    }

    if commit_complete_nav_state && !ledger.owned_objects.is_empty() {
        let mut owned_objects = ledger.owned_objects.iter().collect::<Vec<_>>();
        owned_objects.sort_by(|left, right| {
            left.id
                .cmp(&right.id)
                .then(left.version.cmp(&right.version))
                .then(left.asset.cmp(&right.asset))
        });
        append_canonical_usize(bytes, "ledger.owned_object_count", owned_objects.len());
        for object in owned_objects {
            append_owned_object(bytes, "ledger.owned_object", object);
        }
    }

    if commit_complete_nav_state && !ledger.ethereum_arbitrum_finality_states.is_empty() {
        append_sorted_canonical_commitments(
            bytes,
            "ledger.ethereum_arbitrum_finality_state",
            ledger
                .ethereum_arbitrum_finality_states
                .iter()
                .map(|value| {
                    if pre_age_release_finality_commitments {
                        value.pre_age_release_state_commitment_bytes()
                    } else {
                        value.state_commitment_bytes()
                    }
                }),
        )?;
    }
    if commit_complete_nav_state && !ledger.fast_ingress_campaigns.is_empty() {
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fast_ingress_campaign",
            ledger.fast_ingress_campaigns.iter().map(|value| {
                if pre_age_release_campaign_commitments {
                    value.pre_age_release_state_commitment_bytes()
                } else {
                    value.state_commitment_bytes()
                }
            }),
        )?;
    }
    if commit_complete_nav_state && !ledger.arc_finality_states.is_empty() {
        append_sorted_canonical_commitments(
            bytes,
            "ledger.arc_finality_state",
            ledger
                .arc_finality_states
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
    }
    // Genesis external lanes exist only on chains whose genesis configures
    // them, so a chain without lanes commits exactly the bytes it did before.
    // Unlike its NAV siblings this section is deliberately not gated by
    // `commit_complete_nav_state`: lane records are native supply, so they are
    // committed whenever they exist, at every height.
    if !ledger.external_lanes.is_empty() {
        append_sorted_canonical_commitments(
            bytes,
            "ledger.external_lane",
            ledger
                .external_lanes
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
    }

    if let Some(route) = ledger.solana_route.as_ref() {
        append_canonical_bytes_commitment(
            bytes,
            "ledger.solana_route.v1",
            &serde_json::to_vec(route)?,
        );
    }

    if !ledger.additional_solana_routes.is_empty() {
        append_canonical_bytes_commitment(
            bytes,
            "ledger.additional_solana_routes.v1",
            &serde_json::to_vec(&ledger.additional_solana_routes)?,
        );
    }

    if commit_complete_nav_state && !ledger.beacon_finality_states.is_empty() {
        let mut keys = std::collections::BTreeSet::new();
        for state in &ledger.beacon_finality_states {
            if !keys.insert((&state.route_profile_hash, state.route_epoch)) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "duplicate beacon anchor key",
                ));
            }
        }
        append_sorted_canonical_commitments(
            bytes,
            "ledger.beacon_finality_state",
            ledger
                .beacon_finality_states
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
    }

    let fastlane_state_present = commit_fastlane_state
        && (!ledger.fast_lane_reserves.is_empty()
            || !ledger.fast_lane_deposit_receipts.is_empty()
            || !ledger.redeemed_fast_lane_exit_claims.is_empty()
            || !ledger.fast_lane_asset_rules.is_empty()
            || !ledger.fast_lane_holder_permits.is_empty()
            || !ledger.fastswap_policy_snapshots.is_empty()
            || !ledger.fastswap_committees.is_empty()
            || !ledger.fast_lane_prepare_fences.is_empty()
            || !ledger.fast_lane_checkpoint_anchors.is_empty()
            || ledger.fastpay_recovery_policy.is_some()
            || !ledger.fastpay_recovery_committees.is_empty()
            || !ledger.fastpay_recovery_reveals.is_empty()
            || !ledger.fastpay_version_fences.is_empty()
            || ledger.fastswap_activation_height.is_some());
    if fastlane_state_present {
        append_canonical_bool(bytes, "ledger.fastlane_state.present", true);
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastlane_reserve",
            ledger
                .fast_lane_reserves
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastlane_deposit_receipt",
            ledger
                .fast_lane_deposit_receipts
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        append_sorted_raw_commitments(
            bytes,
            "ledger.fastlane_redeemed_exit_claim",
            ledger
                .redeemed_fast_lane_exit_claims
                .iter()
                .map(|value| value.0.to_vec()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastlane_asset_rule",
            ledger
                .fast_lane_asset_rules
                .iter()
                .map(|value| value.canonical_bytes()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastlane_holder_permit",
            ledger
                .fast_lane_holder_permits
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastswap_policy_snapshot",
            ledger
                .fastswap_policy_snapshots
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastswap_committee",
            ledger
                .fastswap_committees
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastlane_prepare_fence",
            ledger
                .fast_lane_prepare_fences
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        append_sorted_canonical_commitments(
            bytes,
            "ledger.fastlane_checkpoint_anchor",
            ledger
                .fast_lane_checkpoint_anchors
                .iter()
                .map(|value| value.state_commitment_bytes()),
        )?;
        let fastpay_recovery_state_present = ledger.fastpay_recovery_policy.is_some()
            || !ledger.fastpay_recovery_committees.is_empty()
            || !ledger.fastpay_recovery_reveals.is_empty()
            || !ledger.fastpay_version_fences.is_empty();
        if fastpay_recovery_state_present {
            let version = postfiat_types::FastPayRecoveryCommitmentVersion::for_committees(
                &ledger.fastpay_recovery_committees,
            )
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
            append_canonical_bool(bytes, "ledger.fastpay_recovery_state.present", true);
            append_sorted_canonical_commitments(
                bytes,
                "ledger.fastpay_recovery_policy",
                ledger
                    .fastpay_recovery_policy
                    .iter()
                    .map(|value| value.state_commitment_bytes()),
            )?;
            append_sorted_canonical_commitments(
                bytes,
                "ledger.fastpay_recovery_committee",
                ledger
                    .fastpay_recovery_committees
                    .iter()
                    .map(|value| value.state_commitment_bytes()),
            )?;
            append_sorted_canonical_commitments(
                bytes,
                "ledger.fastpay_recovery_reveal",
                ledger
                    .fastpay_recovery_reveals
                    .iter()
                    .map(|value| value.state_commitment_bytes_for_version(version)),
            )?;
            append_sorted_canonical_commitments(
                bytes,
                "ledger.fastpay_version_fence",
                ledger
                    .fastpay_version_fences
                    .iter()
                    .map(|value| value.state_commitment_bytes_for_version(version)),
            )?;
        }
        append_option_u64(
            bytes,
            "ledger.fastswap_activation_height",
            ledger.fastswap_activation_height,
        );
    }

    // Train A additive keyed LedgerState maps: only appended when non-empty so
    // pre-activation state roots remain 100% byte-identical.
    if !ledger.nfts_by_id.is_empty() {
        append_canonical_usize(bytes, "ledger.nfts_by_id_count", ledger.nfts_by_id.len());
        for (nft_id, nft) in &ledger.nfts_by_id {
            append_canonical_str(bytes, "ledger.nfts_by_id.key", nft_id);
            append_nft(bytes, "ledger.nfts_by_id.value", nft);
        }
    }
    if !ledger.used_nft_serials.is_empty() {
        append_canonical_usize(
            bytes,
            "ledger.used_nft_serials_count",
            ledger.used_nft_serials.len(),
        );
        for (nft_id, burned_height) in &ledger.used_nft_serials {
            append_canonical_str(bytes, "ledger.used_nft_serials.key", nft_id);
            append_canonical_u64(bytes, "ledger.used_nft_serials.height", *burned_height);
        }
    }
    if !ledger.nft_collection_policies.is_empty() {
        append_canonical_usize(
            bytes,
            "ledger.nft_collection_policies_count",
            ledger.nft_collection_policies.len(),
        );
        for (policy_key, policy) in &ledger.nft_collection_policies {
            append_canonical_str(bytes, "ledger.nft_collection_policies.key", policy_key);
            append_canonical_str(
                bytes,
                "ledger.nft_collection_policies.issuer",
                &policy.issuer,
            );
            append_canonical_str(
                bytes,
                "ledger.nft_collection_policies.collection_id",
                &policy.collection_id,
            );
            append_canonical_u32(
                bytes,
                "ledger.nft_collection_policies.collection_flags",
                policy.collection_flags,
            );
            append_canonical_u64(
                bytes,
                "ledger.nft_collection_policies.first_minted_height",
                policy.first_minted_height,
            );
        }
    }
    if !ledger.asset_bridge_holds.is_empty() {
        append_canonical_usize(
            bytes,
            "ledger.asset_bridge_holds_count",
            ledger.asset_bridge_holds.len(),
        );
        for (hold_key, hold) in &ledger.asset_bridge_holds {
            append_canonical_str(bytes, "ledger.asset_bridge_holds.key", hold_key);
            append_canonical_str(bytes, "ledger.asset_bridge_holds.hold_key", &hold.hold_key);
            append_canonical_str(bytes, "ledger.asset_bridge_holds.asset_id", &hold.asset_id);
            append_canonical_str(bytes, "ledger.asset_bridge_holds.issuer", &hold.issuer);
            append_canonical_str(
                bytes,
                "ledger.asset_bridge_holds.recipient",
                &hold.recipient,
            );
            append_canonical_u64(bytes, "ledger.asset_bridge_holds.amount", hold.amount);
            append_canonical_u64(
                bytes,
                "ledger.asset_bridge_holds.credit_count",
                hold.credit_count,
            );
            append_canonical_u64(
                bytes,
                "ledger.asset_bridge_holds.created_at_height",
                hold.created_at_height,
            );
            append_canonical_u64(
                bytes,
                "ledger.asset_bridge_holds.last_updated_height",
                hold.last_updated_height,
            );
            append_canonical_str(
                bytes,
                "ledger.asset_bridge_holds.last_reason_code",
                &hold.last_reason_code,
            );
        }
    }
    if !ledger.revoked_fast_lane_holder_permits.is_empty() {
        append_canonical_usize(
            bytes,
            "ledger.revoked_fast_lane_holder_permits_count",
            ledger.revoked_fast_lane_holder_permits.len(),
        );
        for (permit_id, revoked_height) in &ledger.revoked_fast_lane_holder_permits {
            append_canonical_str(
                bytes,
                "ledger.revoked_fast_lane_holder_permits.key",
                permit_id,
            );
            append_canonical_u64(
                bytes,
                "ledger.revoked_fast_lane_holder_permits.height",
                *revoked_height,
            );
        }
    }

    Ok(())
}

// Deliberately exhaustive: adding a consensus LedgerState field must fail the
// build until its state-root commitment and regression are added here.
fn assert_ledger_state_commitment_inventory_complete(ledger: &LedgerState) {
    let LedgerState {
        everyday_retirement_height: _,
        account_parameters: _,
        everyday_key_owners: _,
        scheduled_lane_control: _,
        accounts: _,
        asset_definitions: _,
        trustlines: _,
        escrows: _,
        nfts: _,
        nfts_by_id: _,
        used_nft_serials: _,
        nft_collection_policies: _,
        asset_bridge_holds: _,
        revoked_fast_lane_holder_permits: _,
        offers: _,
        nav_assets: _,
        nav_cutoff: _,
        nav_flow: _,
        nav_ancestors: _,
        nav_reserve_packets: _,
        nav_redemptions: _,
        nav_proof_profiles: _,
        yolo_target_registrations: _,
        yolo_target_receipts: _,
        nav_attestors: _,
        market_ops_policies: _,
        market_ops_envelopes: _,
        fx_fix_states: _,
        fx_fix_reservations: _,
        vault_bridge_receipts: _,
        vault_bridge_bucket_states: _,
        vault_bridge_allocations: _,
        vault_bridge_redemptions: _,
        vault_bridge_deposits: _,
        collected_private_fees: _,
        pftl_uniswap_source_custody: _,
        pftl_uniswap_routes: _,
        pftl_uniswap_receipts: _,
        owned_objects: _,
        fastpay_recovery_policy: _,
        fastpay_recovery_committees: _,
        fastpay_recovery_reveals: _,
        fastpay_version_fences: _,
        fastpay_mint_version: _,
        fast_lane_reserves: _,
        fast_lane_deposit_receipts: _,
        redeemed_fast_lane_exit_claims: _,
        fast_lane_asset_rules: _,
        fast_lane_holder_permits: _,
        fastswap_policy_snapshots: _,
        fastswap_committees: _,
        fast_lane_prepare_fences: _,
        fast_lane_checkpoint_anchors: _,
        fastswap_activation_height: _,
        ethereum_arbitrum_finality_states: _,
        fast_ingress_campaigns: _,
        arc_finality_states: _,
        external_lanes: _,
        beacon_finality_states: _,
        solana_route: _,
        additional_solana_routes: _,
    } = ledger;
}

// Deliberately exhaustive: every replicated top-level domain fails compilation
// when a field is added until its commitment and compatibility disposition are
// reviewed. Nested canonical encoders retain their own field-level tests.
fn assert_genesis_commitment_inventory_complete(genesis: &Genesis) {
    let Genesis {
        shielded_funding: _, // Pinned by genesis_hash.
        account_window_blocks: _,
        account_verification_units: _,
        account_governance: _,
        root_account_hash: _, // Committed by genesis_hash.
        validator_profile: _, // Keys and registration witnesses are committed by genesis_hash.
        chain_id: _,
        protocol_version: _,
        validator_count: _,
        native_supply_atoms: _,
        replicated_state_v2_activation_height: _,
        ordered_history_v2_activation_height: _,
        ledger_engine_activation_height: _,
        ledger_engine_row_version: _,
        bridge_verification_activation_height: _,
        orchard_aware_bridge_claim_activation_height: _,
        pfusdc_source_series_activation_height: _,
        atomic_swap_activation_height: _,
        consensus_v2_activation_height: _,
        compact_vote_activation_height: _,
        // Committed through the genesis hash; the live records are ledger state.
        external_lanes: _,
        external_lane_export_root_activation_height: _,
        // Committed through the genesis hash, and only when set.
        consensus_v2_timeout_qc_merge_activation_height: _,
        // Committed through the genesis hash; it changes only which signed
        // governance actions are accepted, not any state encoding.
        governance_bft_quorum_v1_activation_height: _,
        // Committed through the genesis hash; an execution gate only.
        fastpay_recovery_v2_activation_height: _,
        fee_schedule_v1_activation_height: _,
        fastpay_pruning_v1_activation_height: _,
        escrow_security_v2_activation_height: _,
        solana_epoch_history_bounds_v1_activation_height: _,
        navcoin_valuation_scale_v1_activation_height: _,
        bridge_quorum_policy_v2_activation_height: _,
        bridge_cancel_v2_activation_height: _,
        navcoin_overlay_guardrails_v1_activation_height: _,
        inbound_proof_height: _,
        inbound_bootstrap: _,
        nav_authentication_height: _,
        nav_reserve_routes: _, // Committed by genesis_hash.
        // Committed through the genesis hash; an execution gate only.
        fastpay_compact_recovery_activation_height: _,
        fastpay_require_input_commitment: _,
        // Committed through the genesis hash; an execution gate only.
        orchard_ingress_binding_v1_activation_height: _,
        asset_orchard_sound_circuits_v1_activation_height: _,
        orchard_resource_limits_v1: _,
        dex_fill_budget_v1_activation_height: _,
        // Committed through the genesis hash; an execution gate only.
        orchard_deposit_binding_v1_activation_height: _,
        // Committed through the genesis hash.
        heartbeat_block_activation_height: _,
        // Committed through the genesis hash; it changes block headers only.
        block_clock_activation_height: _,
        late_vote_window_ms: _,
    } = genesis;
}

fn assert_governance_state_commitment_inventory_complete(governance: &GovernanceState) {
    let GovernanceState {
        everyday_retirement_height: _,
        account_parameters: _,
        scheduled_lane_control: _,
        account_governance_nonce: _,
        account_governance_roster: _,
        scheduled_account_roster: _,
        active_validator_count: _,
        active_validators: _,
        crypto_policy_version: _,
        bridge_witness_epoch: _,
        authority_mode: _,
        orchard_pool_paused: _,
        atomic_swap_paused: _,
        validator_registry_updates: _,
        validator_changes: _,
        profile_governance_nonce: _,
        policy_cutover: _,
        decision_history_v1: _,
        cobalt_authority_transitions: _,
        amendment_activation_records: _,
        amendment_supersession_records: _,
        amendment_rollback_records: _,
        governance_agent_dry_run_records: _,
        vault_bridge_route_profiles: _,
        storage_commitment_activations: _,
        storage_commitment_cancellations: _,
        amendments: _,
    } = governance;
}

fn assert_shielded_state_commitment_inventory_complete(shielded: &ShieldedState) {
    let ShieldedState {
        pq_pool_v1: _,
        pq_fixture: _,
        next_note_position: _,
        notes: _,
        nullifiers: _,
        turnstile_events: _,
        orchard: _,
    } = shielded;
}

fn assert_bridge_state_commitment_inventory_complete(bridge: &BridgeState) {
    let BridgeState {
        domains: _,
        transfers: _,
        replay_cache: _,
    } = bridge;
}

fn append_sorted_canonical_commitments<E: std::fmt::Debug>(
    bytes: &mut impl CanonicalSink,
    label: &str,
    values: impl IntoIterator<Item = Result<Vec<u8>, E>>,
) -> io::Result<()> {
    let encoded = values
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{error:?}")))?;
    append_sorted_raw_commitments(bytes, label, encoded)
}

fn append_sorted_raw_commitments(
    bytes: &mut impl CanonicalSink,
    label: &str,
    values: impl IntoIterator<Item = Vec<u8>>,
) -> io::Result<()> {
    let mut encoded = values.into_iter().collect::<Vec<_>>();
    encoded.sort();
    append_canonical_usize(bytes, &format!("{label}_count"), encoded.len());
    for value in encoded {
        append_canonical_bytes_commitment(bytes, label, &value);
    }
    Ok(())
}

pub(super) fn append_shielded_state(bytes: &mut impl CanonicalSink, shielded: &ShieldedState) {
    assert_shielded_state_commitment_inventory_complete(shielded);
    if let Some(pool) = &shielded.pq_pool_v1 {
        use postfiat_types::pq_payment::{PqAsset, PqEpoch, PqHead};
        let PqHead {
            pairs,
            last_page,
            serial_index_root,
            commitment_index_root,
            output_index_root,
            assets,
        } = &pool.head;
        append_canonical_u64(bytes, "pq_pool.v1.pairs", *pairs);
        append_canonical_str(bytes, "pq_pool.v1.last_page", last_page);
        append_canonical_str(bytes, "pq_pool.v1.serials", serial_index_root);
        append_canonical_str(bytes, "pq_pool.v1.commitments", commitment_index_root);
        append_canonical_str(bytes, "pq_pool.v1.outputs", output_index_root);
        append_canonical_usize(bytes, "pq_pool.v1.assets", assets.len());
        for (
            id,
            PqAsset {
                epoch,
                reserve,
                ingress,
                exits,
                fees,
                frozen_epochs_root,
                writable,
            },
        ) in assets
        {
            append_canonical_str(bytes, "pq.asset", id);
            append_canonical_u64(bytes, "pq.epoch", *epoch);
            append_canonical_u64(bytes, "pq.reserve", *reserve);
            append_canonical_u128(bytes, "pq.ingress", *ingress);
            append_canonical_u128(bytes, "pq.exits", *exits);
            append_canonical_u128(bytes, "pq.fees", *fees);
            append_canonical_str(bytes, "pq.frozen", frozen_epochs_root);
            let PqEpoch {
                count,
                frontier,
                anchors,
            } = writable;
            append_canonical_u32(bytes, "pq.count", *count);
            for slot in frontier {
                append_option_str(bytes, "pq.frontier", slot);
            }
            append_canonical_usize(bytes, "pq.anchors", anchors.len());
            for root in anchors {
                append_canonical_str(bytes, "pq.anchor", root);
            }
        }
    }
    if let Some(fixture) = &shielded.pq_fixture {
        append_string_list(bytes, "pq_fixture.commitment", &fixture.commitments);
        append_string_list(bytes, "pq_fixture.serial", &fixture.spent_serials);
        append_canonical_str(bytes, "pq_fixture.root", &fixture.root);
        append_canonical_u64(bytes, "pq_fixture.reserve", fixture.reserve);
    }
    append_canonical_u64(
        bytes,
        "shielded.next_note_position",
        shielded.next_note_position,
    );
    append_canonical_usize(bytes, "shielded.note_count", shielded.notes.len());
    for_each_sorted(
        &shielded.notes,
        |a, b| {
            a.position
                .cmp(&b.position)
                .then_with(|| a.note_id.cmp(&b.note_id))
        },
        |note| append_shielded_note(bytes, "shielded.note", note),
    );
    append_sorted_strings(bytes, "shielded.nullifier", &shielded.nullifiers);
    append_canonical_usize(
        bytes,
        "shielded.turnstile_event_count",
        shielded.turnstile_events.len(),
    );
    for_each_sorted(
        &shielded.turnstile_events,
        |a, b| a.event_id.cmp(&b.event_id),
        |event| append_turnstile_event(bytes, "shielded.turnstile_event", event),
    );
    append_canonical_bool(
        bytes,
        "shielded.orchard.present",
        shielded.orchard.is_some(),
    );
    if let Some(orchard) = &shielded.orchard {
        append_orchard_pool_state(bytes, "shielded.orchard", orchard);
    }
}

pub(super) fn append_bridge_state(bytes: &mut impl CanonicalSink, bridge: &BridgeState) {
    assert_bridge_state_commitment_inventory_complete(bridge);
    append_canonical_usize(bytes, "bridge.domain_count", bridge.domains.len());
    for_each_sorted(
        &bridge.domains,
        |left, right| left.domain_id.cmp(&right.domain_id),
        |domain| append_bridge_domain(bytes, "bridge.domain", domain),
    );
    append_canonical_usize(bytes, "bridge.transfer_count", bridge.transfers.len());
    for transfer in &bridge.transfers {
        append_bridge_transfer(bytes, "bridge.transfer", transfer);
    }
    append_sorted_strings(bytes, "bridge.replay_cache", &bridge.replay_cache);
}

pub(super) fn append_account(bytes: &mut impl CanonicalSink, prefix: &str, account: &Account) {
    append_canonical_str(bytes, &format!("{prefix}.address"), &account.address);
    append_canonical_u64(bytes, &format!("{prefix}.balance"), account.balance);
    append_canonical_u64(bytes, &format!("{prefix}.sequence"), account.sequence);
    append_option_str(
        bytes,
        &format!("{prefix}.public_key_hex"),
        &account.public_key_hex,
    );
    // Flags are committed only when nonzero, so every account that never ran
    // `account_set` (all accounts before require-memo activation) encodes
    // byte-for-byte as before and historical state roots are unchanged.
    if let Some(authority) = &account.root_authority {
        append_canonical_str(
            bytes,
            &format!("{prefix}.root_public_key_hex"),
            &authority.root_public_key_hex,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.everyday_scheme"),
            &authority.everyday_scheme,
        );
        append_canonical_u64(bytes, &format!("{prefix}.key_epoch"), authority.epoch);
        if let Some(seq) = authority.root_sequence {
            append_canonical_u64(bytes, "account.root_sequence", seq);
        }
        if let Some(limit) = authority.spending.limit {
            append_canonical_u64(bytes, "account.spending.limit", limit);
        }
        if authority.spending.window != 0 || authority.spending.used != 0 {
            append_canonical_u64(bytes, "account.spending.window", authority.spending.window);
            append_canonical_u128(bytes, "account.spending.used", authority.spending.used);
        }
        append_canonical_usize(bytes, "account.epoch_count", authority.epochs.len());
        for row in &authority.epochs {
            append_canonical_u64(bytes, "account.epoch", row.epoch);
            append_canonical_str(bytes, "account.epoch.scheme", &row.everyday_scheme);
            append_canonical_str(bytes, "account.epoch.key", &row.public_key_hex);
            if let Some(root) = &row.rotated_root {
                append_canonical_str(bytes, "account.epoch.rotated_root", root);
            }
            append_canonical_bool(bytes, "account.epoch.guard", row.guard);
            append_canonical_u64(bytes, "account.epoch.from", row.active_from_height);
            append_canonical_bool(
                bytes,
                "account.epoch.closed",
                row.superseded_at_height.is_some(),
            );
            if let Some(end) = row.superseded_at_height {
                append_canonical_u64(bytes, "account.epoch.end", end);
            }
        }
        append_canonical_bool(bytes, &format!("{prefix}.free_edit"), authority.free_edit);
        append_canonical_u64(
            bytes,
            &format!("{prefix}.protection_fees"),
            authority.protection_fees,
        );
    }
    if account.flags != 0 {
        append_canonical_u32(bytes, &format!("{prefix}.flags"), account.flags);
    }
}

pub(super) fn append_asset_definition(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    asset: &AssetDefinition,
) {
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &asset.asset_id);
    // Historical ordinary assets retain byte-identical commitment preimages.
    // Source-series assets add both immutable identity links.
    if !asset.source_series_id.is_empty() {
        append_canonical_str(
            bytes,
            &format!("{prefix}.asset_family_id"),
            &asset.asset_family_id,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.source_series_id"),
            &asset.source_series_id,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.source_bucket_id"),
            &asset.source_bucket_id,
        );
    }
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &asset.issuer);
    append_canonical_str(bytes, &format!("{prefix}.code"), &asset.code);
    append_canonical_u32(bytes, &format!("{prefix}.version"), asset.version);
    append_canonical_u8(bytes, &format!("{prefix}.precision"), asset.precision);
    append_canonical_str(
        bytes,
        &format!("{prefix}.display_name"),
        &asset.display_name,
    );
    append_option_u64(bytes, &format!("{prefix}.max_supply"), asset.max_supply);
    append_canonical_bool(
        bytes,
        &format!("{prefix}.requires_authorization"),
        asset.requires_authorization,
    );
    append_canonical_bool(
        bytes,
        &format!("{prefix}.freeze_enabled"),
        asset.freeze_enabled,
    );
    append_canonical_bool(
        bytes,
        &format!("{prefix}.clawback_enabled"),
        asset.clawback_enabled,
    );
}

pub(super) fn append_trustline(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    trustline: &TrustLine,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.trustline_id"),
        &trustline.trustline_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.account"), &trustline.account);
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &trustline.issuer);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &trustline.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.limit"), trustline.limit);
    append_canonical_u64(bytes, &format!("{prefix}.balance"), trustline.balance);
    append_canonical_bool(bytes, &format!("{prefix}.authorized"), trustline.authorized);
    append_canonical_bool(bytes, &format!("{prefix}.frozen"), trustline.frozen);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.reserve_paid"),
        trustline.reserve_paid,
    );
}

fn append_creation_intent(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    intent: Option<&postfiat_types::root_accounts::AccountIntent>,
) {
    if let Some(intent) = intent {
        append_canonical_u8(
            bytes,
            &format!("{prefix}.creation_hash"),
            match intent.chain_hash {
                postfiat_types::root_accounts::ChainHash::Sha3_384 => 1,
                postfiat_types::root_accounts::ChainHash::Sha384 => 2,
            },
        );
        append_canonical_str(bytes, &format!("{prefix}.creation_intent"), &intent.id);
    }
}

pub(super) fn append_escrow(bytes: &mut impl CanonicalSink, prefix: &str, escrow: &Escrow) {
    append_creation_intent(bytes, prefix, escrow.creation_intent.as_ref());
    append_canonical_str(bytes, &format!("{prefix}.escrow_id"), &escrow.escrow_id);
    append_canonical_str(bytes, &format!("{prefix}.owner"), &escrow.owner);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.owner_sequence"),
        escrow.owner_sequence,
    );
    append_canonical_str(bytes, &format!("{prefix}.recipient"), &escrow.recipient);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &escrow.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.amount"), escrow.amount);
    append_canonical_u64(bytes, &format!("{prefix}.fee"), escrow.fee);
    append_canonical_str(bytes, &format!("{prefix}.condition"), &escrow.condition);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finish_after"),
        escrow.finish_after,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.cancel_after"),
        escrow.cancel_after,
    );
    append_canonical_str(bytes, &format!("{prefix}.state"), &escrow.state);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.created_height"),
        escrow.created_height,
    );
}

pub(super) fn append_nft(bytes: &mut impl CanonicalSink, prefix: &str, nft: &NftDefinition) {
    append_canonical_str(bytes, &format!("{prefix}.nft_id"), &nft.nft_id);
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &nft.issuer);
    append_canonical_str(
        bytes,
        &format!("{prefix}.collection_id"),
        &nft.collection_id,
    );
    append_canonical_u64(bytes, &format!("{prefix}.serial"), nft.serial);
    append_canonical_str(bytes, &format!("{prefix}.owner"), &nft.owner);
    append_canonical_str(
        bytes,
        &format!("{prefix}.metadata_hash"),
        &nft.metadata_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.metadata_uri"), &nft.metadata_uri);
    append_canonical_u32(bytes, &format!("{prefix}.flags"), nft.flags);
    append_canonical_u32(
        bytes,
        &format!("{prefix}.collection_flags"),
        nft.collection_flags,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.issuer_transfer_fee"),
        nft.issuer_transfer_fee,
    );
    append_canonical_bool(bytes, &format!("{prefix}.burned"), nft.burned);
    if !nft.offers.is_empty() {
        append_canonical_usize(bytes, &format!("{prefix}.offer_count"), nft.offers.len());
        for offer in &nft.offers {
            append_canonical_str(bytes, &format!("{prefix}.offer.id"), &offer.id);
            append_canonical_str(bytes, &format!("{prefix}.offer.maker"), &offer.maker);
            append_canonical_bool(bytes, &format!("{prefix}.offer.sell"), offer.sell);
            append_canonical_u64(bytes, &format!("{prefix}.offer.price"), offer.price);
            append_canonical_u64(bytes, &format!("{prefix}.offer.expires"), offer.expires);
        }
    }
}

#[test]
fn nft_offer_commitment_binds_price_and_removal() {
    let mut nft: NftDefinition = serde_json::from_value(serde_json::json!({
        "nft_id":"a","issuer":"b","owner":"b","collection_id":"c","serial":1,"metadata_hash":"d"
    }))
    .unwrap();
    let digest = |n: &NftDefinition| {
        let mut sink = StreamingCanonicalHasher::new("test");
        append_nft(&mut sink, "nft", n);
        sink.finish()
    };
    let empty = digest(&nft);
    nft.offers.push(postfiat_types::NftOffer {
        id: "id".into(),
        maker: "b".into(),
        sell: true,
        price: 3,
        expires: 20,
    });
    let listed = digest(&nft);
    assert_ne!(empty, listed);
    nft.offers[0].price += 1;
    assert_ne!(digest(&nft), listed);
    nft.offers.clear();
    assert_eq!(digest(&nft), empty);
}

pub(super) fn append_offer(bytes: &mut impl CanonicalSink, prefix: &str, offer: &Offer) {
    append_creation_intent(bytes, prefix, offer.creation_intent.as_ref());
    append_canonical_str(bytes, &format!("{prefix}.offer_id"), &offer.offer_id);
    append_canonical_str(bytes, &format!("{prefix}.owner"), &offer.owner);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.owner_sequence"),
        offer.owner_sequence,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.taker_gets_asset_id"),
        &offer.taker_gets_asset_id,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.taker_gets_amount_remaining"),
        offer.taker_gets_amount_remaining,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.taker_pays_asset_id"),
        &offer.taker_pays_asset_id,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.taker_pays_amount_remaining"),
        offer.taker_pays_amount_remaining,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.original_taker_gets_amount"),
        offer.original_taker_gets_amount,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.original_taker_pays_amount"),
        offer.original_taker_pays_amount,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.created_height"),
        offer.created_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.expiration_height"),
        offer.expiration_height,
    );
    append_canonical_u64(bytes, &format!("{prefix}.reserve_paid"), offer.reserve_paid);
    append_canonical_str(bytes, &format!("{prefix}.state"), &offer.state);
}

pub(super) fn append_nav_tracked_asset(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    nav_asset: &NavTrackedAsset,
) {
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &nav_asset.asset_id);
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &nav_asset.issuer);
    append_canonical_str(
        bytes,
        &format!("{prefix}.reserve_operator"),
        &nav_asset.reserve_operator,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.proof_profile"),
        &nav_asset.proof_profile,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.valuation_unit"),
        &nav_asset.valuation_unit,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.redemption_account"),
        &nav_asset.redemption_account,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finalized_epoch"),
        nav_asset.finalized_epoch,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.nav_per_unit"),
        nav_asset.nav_per_unit,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.circulating_supply"),
        nav_asset.circulating_supply,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.finalized_reserve_packet_hash"),
        &nav_asset.finalized_reserve_packet_hash,
    );
    append_canonical_bool(bytes, &format!("{prefix}.halted"), nav_asset.halted);
    append_canonical_str(
        bytes,
        &format!("{prefix}.halt_reason"),
        &nav_asset.halt_reason,
    );
}

pub(super) fn append_nav_reserve_packet(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    packet: &NavReservePacket,
    commit_complete_nav_state: bool,
) {
    append_canonical_str(bytes, &format!("{prefix}.packet_id"), &packet.packet_id);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &packet.asset_id);
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &packet.issuer);
    append_canonical_str(bytes, &format!("{prefix}.submitter"), &packet.submitter);
    append_canonical_u64(bytes, &format!("{prefix}.epoch"), packet.epoch);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.nav_per_unit"),
        packet.nav_per_unit,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.circulating_supply"),
        packet.circulating_supply,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.verified_net_assets"),
        packet.verified_net_assets,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.proof_profile"),
        &packet.proof_profile,
    );
    append_canonical_str(bytes, &format!("{prefix}.source_root"), &packet.source_root);
    append_canonical_str(
        bytes,
        &format!("{prefix}.attestor_root"),
        &packet.attestor_root,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.reserve_packet_hash"),
        &packet.reserve_packet_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.state"), &packet.state);
    append_canonical_str(
        bytes,
        &format!("{prefix}.challenge_hash"),
        &packet.challenge_hash,
    );
    if !commit_complete_nav_state {
        return;
    }
    if packet.submitted_at_height != 0 {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.submitted_at_height"),
            packet.submitted_at_height,
        );
    }
    if !packet.reserve_accounts.is_empty() {
        append_sorted_strings(
            bytes,
            &format!("{prefix}.reserve_account"),
            &packet.reserve_accounts,
        );
    }
    if !packet.challenger.is_empty() {
        append_canonical_str(bytes, &format!("{prefix}.challenger"), &packet.challenger);
    }
    if packet.challenge_bond != 0 {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.challenge_bond"),
            packet.challenge_bond,
        );
    }
    if !packet.attestations.is_empty() {
        let mut attestations = packet.attestations.iter().collect::<Vec<_>>();
        attestations.sort_by(|left, right| {
            left.attestor
                .cmp(&right.attestor)
                .then(left.observation_root.cmp(&right.observation_root))
                .then(left.attested_at_height.cmp(&right.attested_at_height))
        });
        append_canonical_usize(
            bytes,
            &format!("{prefix}.attestation_count"),
            attestations.len(),
        );
        for attestation in attestations {
            append_nav_reserve_attestation(bytes, &format!("{prefix}.attestation"), attestation);
        }
    }
    if !packet.sp1_proof_bytes.is_empty() {
        append_canonical_bytes_commitment(
            bytes,
            &format!("{prefix}.sp1_proof_bytes"),
            &packet.sp1_proof_bytes,
        );
    }
    if !packet.sp1_public_values.is_empty() {
        append_canonical_bytes_commitment(
            bytes,
            &format!("{prefix}.sp1_public_values"),
            &packet.sp1_public_values,
        );
    }
    if !packet.public_values_schema.is_empty() {
        append_canonical_str(
            bytes,
            &format!("{prefix}.public_values_schema"),
            &packet.public_values_schema,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.source_manifest_hash"),
            &packet.source_manifest_hash,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.valuation_unit_id"),
            &packet.valuation_unit_id,
        );
        for (field, value) in [
            ("observation_not_before", packet.observation_not_before),
            ("observation_not_after", packet.observation_not_after),
            (
                "proof_verified_net_assets",
                packet.proof_verified_net_assets,
            ),
            ("consensus_overlay_value", packet.consensus_overlay_value),
            ("gross_assets", packet.gross_assets),
            ("total_liabilities", packet.total_liabilities),
            (
                "cryptographically_verified_value",
                packet.cryptographically_verified_value,
            ),
            ("attested_value", packet.attested_value),
            ("controlled_value", packet.controlled_value),
        ] {
            append_canonical_u64(bytes, &format!("{prefix}.{field}"), value);
        }
        append_canonical_u64(
            bytes,
            &format!("{prefix}.source_count"),
            u64::from(packet.source_count),
        );
        for (group, counts) in [
            ("quantity", packet.quantity_trust_counts),
            ("valuation", packet.valuation_trust_counts),
        ] {
            append_canonical_u64(
                bytes,
                &format!("{prefix}.{group}_cryptographic_sources"),
                u64::from(counts.cryptographic),
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.{group}_attested_sources"),
                u64::from(counts.attested),
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.{group}_controlled_sources"),
                u64::from(counts.controlled),
            );
        }
        append_canonical_str(
            bytes,
            &format!("{prefix}.quantity_trust_root"),
            &packet.quantity_trust_root,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.valuation_trust_root"),
            &packet.valuation_trust_root,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.source_disclosure_root"),
            &packet.source_disclosure_root,
        );
    }
}

pub(super) fn append_nav_reserve_attestation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    attestation: &NavReserveAttestation,
) {
    append_canonical_str(bytes, &format!("{prefix}.attestor"), &attestation.attestor);
    append_canonical_bool(bytes, &format!("{prefix}.pass"), attestation.pass);
    append_canonical_str(
        bytes,
        &format!("{prefix}.observation_root"),
        &attestation.observation_root,
    );
    if attestation.attested_at_height != 0 {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.attested_at_height"),
            attestation.attested_at_height,
        );
    }
}

pub(super) fn append_nav_proof_profile(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    profile: &NavProofProfile,
    commit_sp1_fields: bool,
) {
    append_canonical_str(bytes, &format!("{prefix}.profile_id"), &profile.profile_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.registered_by"),
        &profile.registered_by,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.verifier_kind"),
        &profile.verifier_kind,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_class"),
        &profile.source_class,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.max_snapshot_age_blocks"),
        profile.max_snapshot_age_blocks,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.challenge_window_blocks"),
        profile.challenge_window_blocks,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.max_epoch_gap_blocks"),
        profile.max_epoch_gap_blocks,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.settle_deadline_blocks"),
        profile.settle_deadline_blocks,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.min_challenge_bond"),
        profile.min_challenge_bond,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.min_attestations"),
        profile.min_attestations,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.tolerance_bp"),
        profile.tolerance_bp,
    );
    if profile.bridge_observer_min_confirmations != 0 {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.bridge_observer_min_confirmations"),
            profile.bridge_observer_min_confirmations,
        );
    }
    append_canonical_str(
        bytes,
        &format!("{prefix}.valuation_policy_hash"),
        &profile.valuation_policy_hash,
    );
    if !commit_sp1_fields {
        return;
    }
    if !profile.vault_bridge_route_policy_hash.is_empty() {
        append_canonical_str(
            bytes,
            &format!("{prefix}.vault_bridge_route_policy_hash"),
            &profile.vault_bridge_route_policy_hash,
        );
    }
    append_canonical_str(
        bytes,
        &format!("{prefix}.sp1_program_vkey"),
        &profile.sp1_program_vkey,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.sp1_proof_encoding"),
        &profile.sp1_proof_encoding,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.max_proof_bytes"),
        profile.max_proof_bytes,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.max_public_values_bytes"),
        profile.max_public_values_bytes,
    );
    if !profile.public_values_schema.is_empty() {
        append_canonical_str(
            bytes,
            &format!("{prefix}.public_values_schema"),
            &profile.public_values_schema,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.source_manifest_hash"),
            &profile.source_manifest_hash,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.valuation_unit_id"),
            &profile.valuation_unit_id,
        );
        append_canonical_u64(
            bytes,
            &format!("{prefix}.max_observation_span_blocks"),
            profile.max_observation_span_blocks,
        );
        append_canonical_bool(
            bytes,
            &format!("{prefix}.allow_controlled_sources"),
            profile.allow_controlled_sources,
        );
    }
}

pub(super) fn append_nav_attestor(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    attestor: &NavAttestor,
) {
    append_canonical_str(bytes, &format!("{prefix}.address"), &attestor.address);
    append_canonical_str(bytes, &format!("{prefix}.domain"), &attestor.domain);
    append_canonical_u64(bytes, &format!("{prefix}.bond"), attestor.bond);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.registered_at_height"),
        attestor.registered_at_height,
    );
}

pub(super) fn append_market_ops_policy(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    policy: &MarketOpsPolicyRegistration,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.program_id"),
        &bytes_to_hex(&policy.program_id),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.policy_hash"),
        &bytes_to_hex(&policy.policy_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.parameter_hash"),
        &bytes_to_hex(&policy.parameter_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.venue_id"),
        &bytes_to_hex(&policy.venue_id),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.pool_config_hash"),
        &bytes_to_hex(&policy.pool_config_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.hook_code_hash"),
        &bytes_to_hex(&policy.hook_code_hash),
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.activation_epoch"),
        policy.activation_epoch,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.deactivation_epoch"),
        policy.deactivation_epoch,
    );
}

pub(super) fn append_fx_fix_packet(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    packet: &FxFixPacketV1,
) {
    append_canonical_u32(
        bytes,
        &format!("{prefix}.version"),
        u32::from(packet.version),
    );
    append_canonical_str(bytes, &format!("{prefix}.schema"), &packet.schema);
    append_canonical_str(bytes, &format!("{prefix}.operator"), &packet.operator);
    append_canonical_str(
        bytes,
        &format!("{prefix}.base_asset_id"),
        &packet.base_asset_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.quote_asset_id"),
        &packet.quote_asset_id,
    );
    append_canonical_u64(bytes, &format!("{prefix}.epoch"), packet.epoch);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.ratio_numerator"),
        packet.ratio_numerator,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.ratio_denominator"),
        packet.ratio_denominator,
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.band_bps"),
        u32::from(packet.band_bps),
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.fee_bps"),
        u32::from(packet.fee_bps),
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.valid_from_height"),
        packet.valid_from_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.expires_at_height"),
        packet.expires_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.minimum_base_atoms"),
        packet.minimum_base_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.capacity_base_atoms"),
        packet.capacity_base_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.capacity_quote_atoms"),
        packet.capacity_quote_atoms,
    );
    append_canonical_u32(bytes, &format!("{prefix}.max_fills"), packet.max_fills);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_label"),
        &packet.source_label,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_observation_commitment"),
        &packet.source_observation_commitment,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.governance_policy_hash"),
        &packet.governance_policy_hash,
    );
    append_option_str(
        bytes,
        &format!("{prefix}.previous_fix_hash"),
        &packet.previous_fix_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.packet_hash"), &packet.packet_hash);
}

pub(super) fn append_fx_fix_state(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    state: &FxFixStateV1,
) {
    append_fx_fix_packet(bytes, &format!("{prefix}.packet"), &state.packet);
    append_canonical_bool(bytes, &format!("{prefix}.paused"), state.paused);
    append_canonical_u32(bytes, &format!("{prefix}.fill_count"), state.fill_count);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.registered_at_height"),
        state.registered_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.last_updated_height"),
        state.last_updated_height,
    );
}

pub(super) fn append_fx_fix_reservation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    reservation: &FxFixReservationV1,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.reservation_id"),
        &reservation.reservation_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.fix_packet_hash"),
        &reservation.fix_packet_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.operator"), &reservation.operator);
    append_canonical_str(
        bytes,
        &format!("{prefix}.action_binding_hash"),
        &reservation.action_binding_hash,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.base_atoms"),
        reservation.base_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.quote_atoms"),
        reservation.quote_atoms,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.wallet_intent_hash"),
        &reservation.wallet_intent_hash,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.reservation_nonce"),
        &reservation.reservation_nonce,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.created_at_height"),
        reservation.created_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.expires_at_height"),
        reservation.expires_at_height,
    );
    append_canonical_str(bytes, &format!("{prefix}.state"), &reservation.state);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.terminal_at_height"),
        reservation.terminal_at_height,
    );
}

pub(super) fn append_finalized_market_ops_envelope(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    record: &FinalizedMarketOpsEnvelope,
) {
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &record.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.epoch"), record.epoch);
    append_canonical_str(
        bytes,
        &format!("{prefix}.envelope_hash"),
        &record.envelope_hash,
    );
    append_market_ops_envelope(bytes, &format!("{prefix}.envelope"), &record.envelope);
    append_canonical_bool(
        bytes,
        &format!("{prefix}.policy_inputs.present"),
        record.policy_inputs.is_some(),
    );
    if let Some(policy_inputs) = &record.policy_inputs {
        append_market_ops_policy_inputs(bytes, &format!("{prefix}.policy_inputs"), policy_inputs);
    }
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finalized_at_height"),
        record.finalized_at_height,
    );
}

pub(super) fn append_vault_bridge_receipt(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    receipt: &VaultBridgeReceipt,
) {
    append_canonical_str(bytes, &format!("{prefix}.receipt_id"), &receipt.receipt_id);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &receipt.asset_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_domain"),
        &receipt.source_domain,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_asset"),
        &receipt.source_asset,
    );
    append_canonical_str(bytes, &format!("{prefix}.claim_type"), &receipt.claim_type);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        receipt.amount_atoms,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_tx_or_attestation"),
        &receipt.source_tx_or_attestation,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.finality_ref"),
        &receipt.finality_ref,
    );
    append_canonical_str(bytes, &format!("{prefix}.vault_id"), &receipt.vault_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.policy_hash"),
        &receipt.policy_hash,
    );
    append_canonical_u64(bytes, &format!("{prefix}.haircut_bps"), receipt.haircut_bps);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.counted_value_atoms"),
        receipt.counted_value_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.allocated_value_atoms"),
        receipt.allocated_value_atoms,
    );
    append_canonical_str(bytes, &format!("{prefix}.bucket_id"), &receipt.bucket_id);
    append_canonical_str(bytes, &format!("{prefix}.status"), &receipt.status);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.created_at_height"),
        receipt.created_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finalized_at_height"),
        receipt.finalized_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.counted_at_height"),
        receipt.counted_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.expires_at_height"),
        receipt.expires_at_height,
    );
    append_canonical_bool(
        bytes,
        &format!("{prefix}.bridge_deposit_evidence.present"),
        receipt.bridge_deposit_evidence.is_some(),
    );
    if let Some(evidence) = &receipt.solana_deposit_evidence {
        append_canonical_bytes_commitment(
            bytes,
            &format!("{prefix}.solana_deposit"),
            &serde_json::to_vec(evidence).expect("Solana evidence contains JSON primitives"),
        );
    }
    if let Some(evidence) = &receipt.bridge_deposit_evidence {
        append_vault_bridge_deposit_evidence(
            bytes,
            &format!("{prefix}.bridge_deposit_evidence"),
            evidence,
        );
    }
}

pub(super) fn append_vault_bridge_deposit_evidence(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    evidence: &VaultBridgeDepositEvidence,
) {
    append_canonical_u64(
        bytes,
        &format!("{prefix}.source_chain_id"),
        evidence.source_chain_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.vault_address"),
        &evidence.vault_address,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.token_address"),
        &evidence.token_address,
    );
    append_canonical_str(bytes, &format!("{prefix}.depositor"), &evidence.depositor);
    append_canonical_str(
        bytes,
        &format!("{prefix}.pftl_recipient"),
        &evidence.pftl_recipient,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.pftl_recipient_hash"),
        &evidence.pftl_recipient_hash,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        evidence.amount_atoms,
    );
    append_canonical_str(bytes, &format!("{prefix}.nonce"), &evidence.nonce);
    append_canonical_str(bytes, &format!("{prefix}.deposit_id"), &evidence.deposit_id);
    append_canonical_str(bytes, &format!("{prefix}.block_hash"), &evidence.block_hash);
    append_canonical_str(bytes, &format!("{prefix}.tx_hash"), &evidence.tx_hash);
    append_canonical_u64(bytes, &format!("{prefix}.log_index"), evidence.log_index);
}

pub(super) fn append_vault_bridge_deposit_record(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    record: &VaultBridgeDepositRecord,
    legacy_vault_bridge_deposit_attestation_fields: bool,
) {
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &record.asset_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.evidence_root"),
        &record.evidence_root,
    );
    append_vault_bridge_deposit_evidence(bytes, &format!("{prefix}.evidence"), &record.evidence);
    append_canonical_str(bytes, &format!("{prefix}.policy_hash"), &record.policy_hash);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_proof_kind"),
        &record.source_proof_kind,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_proof_hash"),
        &record.source_proof_hash,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_public_values_hash"),
        &record.source_public_values_hash,
    );
    if !record.source_nullifier.is_empty() {
        append_canonical_str(
            bytes,
            &format!("{prefix}.source_nullifier"),
            &record.source_nullifier,
        );
    }
    append_canonical_str(bytes, &format!("{prefix}.proposer"), &record.proposer);
    append_canonical_str(bytes, &format!("{prefix}.status"), &record.status);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.submitted_at_height"),
        record.submitted_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finalized_at_height"),
        record.finalized_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.expires_at_height"),
        record.expires_at_height,
    );
    append_canonical_str(bytes, &format!("{prefix}.challenger"), &record.challenger);
    append_canonical_str(
        bytes,
        &format!("{prefix}.challenge_hash"),
        &record.challenge_hash,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.challenge_bond"),
        record.challenge_bond,
    );
    if !record.attestations.is_empty() {
        let mut attestations = record.attestations.iter().collect::<Vec<_>>();
        attestations.sort_by(|left, right| {
            left.attestor
                .cmp(&right.attestor)
                .then(left.observation_root.cmp(&right.observation_root))
        });
        append_canonical_usize(
            bytes,
            &format!("{prefix}.attestation_count"),
            attestations.len(),
        );
        for attestation in attestations {
            append_vault_bridge_deposit_attestation(
                bytes,
                &format!("{prefix}.attestation"),
                attestation,
                legacy_vault_bridge_deposit_attestation_fields,
            );
        }
    }
}

pub(super) fn append_vault_bridge_deposit_attestation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    attestation: &VaultBridgeDepositAttestation,
    legacy_vault_bridge_deposit_attestation_fields: bool,
) {
    append_canonical_str(bytes, &format!("{prefix}.attestor"), &attestation.attestor);
    append_canonical_bool(bytes, &format!("{prefix}.pass"), attestation.pass);
    append_canonical_str(
        bytes,
        &format!("{prefix}.observation_root"),
        &attestation.observation_root,
    );
    if !legacy_vault_bridge_deposit_attestation_fields {
        append_canonical_bool(
            bytes,
            &format!("{prefix}.observation.present"),
            attestation.observation.is_some(),
        );
        if let Some(observation) = &attestation.observation {
            append_vault_bridge_deposit_observation(
                bytes,
                &format!("{prefix}.observation"),
                observation,
            );
        }
    }
    append_canonical_u64(
        bytes,
        &format!("{prefix}.attested_at_height"),
        attestation.attested_at_height,
    );
}

pub(super) fn append_vault_bridge_deposit_observation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    observation: &VaultBridgeDepositObservation,
) {
    append_canonical_bool(bytes, &format!("{prefix}.tx_exists"), observation.tx_exists);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.receipt_status"),
        observation.receipt_status,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.source_chain_id"),
        observation.source_chain_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.vault_address"),
        &observation.vault_address,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.token_address"),
        &observation.token_address,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.depositor"),
        &observation.depositor,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        observation.amount_atoms,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.deposit_id"),
        &observation.deposit_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.block_hash"),
        &observation.block_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.tx_hash"), &observation.tx_hash);
    append_canonical_u64(bytes, &format!("{prefix}.log_index"), observation.log_index);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.confirmation_depth"),
        observation.confirmation_depth,
    );
}

pub(super) fn append_vault_bridge_bucket(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    bucket: &VaultBridgeBucketState,
) {
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &bucket.asset_id);
    append_canonical_str(bytes, &format!("{prefix}.bucket_id"), &bucket.bucket_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_domain"),
        &bucket.source_domain,
    );
    append_canonical_str(bytes, &format!("{prefix}.policy_hash"), &bucket.policy_hash);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.gross_receipt_atoms"),
        bucket.gross_receipt_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.counted_value_atoms"),
        bucket.counted_value_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.outstanding_vault_bridge_atoms"),
        bucket.outstanding_vault_bridge_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.nav_subscription_allocations_atoms"),
        bucket.nav_subscription_allocations_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.redemption_queue_atoms"),
        bucket.redemption_queue_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.other_allocations_atoms"),
        bucket.other_allocations_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.impairment_factor_bps"),
        bucket.impairment_factor_bps,
    );
    append_canonical_str(bytes, &format!("{prefix}.status"), &bucket.status);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.last_packet_epoch"),
        bucket.last_packet_epoch,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.last_updated_height"),
        bucket.last_updated_height,
    );
}

pub(super) fn append_vault_bridge_allocation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    allocation: &VaultBridgeAllocation,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.allocation_id"),
        &allocation.allocation_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.receipt_id"),
        &allocation.receipt_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &allocation.asset_id);
    append_canonical_str(bytes, &format!("{prefix}.bucket_id"), &allocation.bucket_id);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        allocation.amount_atoms,
    );
    append_canonical_str(bytes, &format!("{prefix}.purpose"), &allocation.purpose);
    append_canonical_str(
        bytes,
        &format!("{prefix}.consumer_id"),
        &allocation.consumer_id,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.created_at_height"),
        allocation.created_at_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.retired_at_height"),
        allocation.retired_at_height,
    );
    if allocation.last_release_height != 0 {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.released_atoms"),
            allocation.released_atoms,
        );
        append_canonical_u64(
            bytes,
            &format!("{prefix}.last_release_height"),
            allocation.last_release_height,
        );
    }
}

pub(super) fn append_vault_bridge_redemption(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    redemption: &VaultBridgeRedemption,
    legacy_domainless_withdrawal_packet: bool,
) {
    append_creation_intent(bytes, prefix, redemption.creation_intent.as_ref());
    append_canonical_str(
        bytes,
        &format!("{prefix}.redemption_id"),
        &redemption.redemption_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.owner"), &redemption.owner);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.owner_sequence"),
        redemption.owner_sequence,
    );
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &redemption.issuer);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &redemption.asset_id);
    append_canonical_str(bytes, &format!("{prefix}.bucket_id"), &redemption.bucket_id);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        redemption.amount_atoms,
    );
    append_canonical_u64(bytes, &format!("{prefix}.epoch"), redemption.epoch);
    append_canonical_str(
        bytes,
        &format!("{prefix}.reserve_packet_hash"),
        &redemption.reserve_packet_hash,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.destination_ref"),
        &redemption.destination_ref,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.settled_atoms"),
        redemption.settled_atoms,
    );
    append_canonical_str(bytes, &format!("{prefix}.state"), &redemption.state);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.created_at_height"),
        redemption.created_at_height,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.settlement_receipt_hash"),
        &redemption.settlement_receipt_hash,
    );
    append_vault_bridge_withdrawal_packet(
        bytes,
        &format!("{prefix}.withdrawal_packet"),
        &redemption.withdrawal_packet,
        legacy_domainless_withdrawal_packet,
    );
    let legacy_packet_hash = if legacy_domainless_withdrawal_packet {
        Some(legacy_domainless_vault_bridge_withdrawal_packet_hash(
            &redemption.withdrawal_packet,
        ))
    } else {
        None
    };
    let legacy_evm_digest = if legacy_domainless_withdrawal_packet {
        legacy_domainless_vault_bridge_withdrawal_packet_evm_digest(&redemption.withdrawal_packet)
    } else {
        None
    };
    append_canonical_str(
        bytes,
        &format!("{prefix}.withdrawal_packet_hash"),
        legacy_packet_hash
            .as_deref()
            .unwrap_or(&redemption.withdrawal_packet_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.withdrawal_packet_evm_digest"),
        legacy_evm_digest
            .as_deref()
            .unwrap_or(&redemption.withdrawal_packet_evm_digest),
    );
    if !redemption.withdrawal_observations.is_empty() {
        let mut observations = redemption
            .withdrawal_observations
            .iter()
            .collect::<Vec<_>>();
        observations.sort_by(|left, right| {
            left.attestor
                .cmp(&right.attestor)
                .then(left.observation_root.cmp(&right.observation_root))
        });
        append_canonical_usize(
            bytes,
            &format!("{prefix}.withdrawal_observation_count"),
            observations.len(),
        );
        for observation in observations {
            append_vault_bridge_withdrawal_execution_attestation(
                bytes,
                &format!("{prefix}.withdrawal_observation"),
                observation,
            );
        }
    }
}

pub(super) fn append_vault_bridge_withdrawal_execution_attestation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    attestation: &VaultBridgeWithdrawalExecutionAttestation,
) {
    append_canonical_str(bytes, &format!("{prefix}.attestor"), &attestation.attestor);
    append_canonical_str(
        bytes,
        &format!("{prefix}.observation_root"),
        &attestation.observation_root,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.signature_hex"),
        &attestation.signature_hex,
    );
    append_vault_bridge_withdrawal_execution_observation(
        bytes,
        &format!("{prefix}.observation"),
        &attestation.observation,
    );
}

pub(super) fn append_vault_bridge_withdrawal_execution_observation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    observation: &VaultBridgeWithdrawalExecutionObservation,
) {
    append_canonical_bool(bytes, &format!("{prefix}.tx_exists"), observation.tx_exists);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.receipt_status"),
        observation.receipt_status,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.source_chain_id"),
        observation.source_chain_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.vault_address"),
        &observation.vault_address,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.token_address"),
        &observation.token_address,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.recipient"),
        &observation.recipient,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        observation.amount_atoms,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.withdrawal_id"),
        &observation.withdrawal_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.withdrawal_packet_hash"),
        &observation.withdrawal_packet_hash,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.block_hash"),
        &observation.block_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.tx_hash"), &observation.tx_hash);
    append_canonical_u64(bytes, &format!("{prefix}.log_index"), observation.log_index);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.confirmation_depth"),
        observation.confirmation_depth,
    );
}

pub(super) fn append_vault_bridge_withdrawal_packet(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    packet: &VaultBridgeWithdrawalPacket,
    legacy_domainless: bool,
) {
    append_canonical_u64(
        bytes,
        &format!("{prefix}.pftl_chain_id"),
        packet.pftl_chain_id,
    );
    if !legacy_domainless {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.source_chain_id"),
            packet.source_chain_id,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.vault_address"),
            &packet.vault_address,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.token_address"),
            &packet.token_address,
        );
    }
    append_canonical_str(
        bytes,
        &format!("{prefix}.vault_bridge_asset_id"),
        &packet.vault_bridge_asset_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.burn_tx_id"), &packet.burn_tx_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.withdrawal_id"),
        &packet.withdrawal_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.recipient"), &packet.recipient);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        packet.amount_atoms,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_bucket_id"),
        &packet.source_bucket_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.destination_hash"),
        &packet.destination_hash,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finalized_height"),
        packet.finalized_height,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.evidence_root"),
        &packet.evidence_root,
    );
}

#[cfg(test)]
#[path = "b23_facility_commitment_tests.rs"]
mod b23_facility_commitment_tests;

pub(super) fn append_pftl_uniswap_route(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    route: &PftlUniswapConsensusRouteState,
) {
    append_canonical_str(bytes, &format!("{prefix}.route_id"), &route.route_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.route_family"),
        &route.route_family,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.route_config_digest"),
        &route.route_config_digest,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.route_trust_class"),
        &route.route_trust_class,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.native_nav_asset_id"),
        &route.native_nav_asset_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.settlement_asset_id"),
        &route.settlement_asset_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.handoff_controller"),
        &route.handoff_controller,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.settlement_adapter"),
        &route.settlement_adapter,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.wrapped_navcoin_token"),
        &route.wrapped_navcoin_token,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.ethereum_chain_id"),
        route.ethereum_chain_id,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.route_supply_cap_atoms"),
        route.route_supply_cap_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.packet_notional_cap_atoms"),
        route.packet_notional_cap_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.latest_finalized_nav_epoch"),
        route.latest_finalized_nav_epoch,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.return_finality_blocks"),
        route.return_finality_blocks,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.authorized_valid_supply_atoms"),
        route.authorized_valid_supply_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.pftl_spendable_supply_atoms"),
        route.pftl_spendable_supply_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.ethereum_spendable_supply_atoms"),
        route.ethereum_spendable_supply_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.other_registered_venue_supply_atoms"),
        route.other_registered_venue_supply_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.outstanding_bridge_claims_atoms"),
        route.outstanding_bridge_claims_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.pending_return_import_claims_atoms"),
        route.pending_return_import_claims_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.settlement_reserve_atoms"),
        route.settlement_reserve_atoms,
    );
    append_canonical_bool(bytes, &format!("{prefix}.paused"), route.paused);
    if let Some(v2) = &route.v2 {
        append_canonical_bool(
            bytes,
            &format!("{prefix}.live_value_enabled"),
            route.live_value_enabled,
        );
        if let Some(ethereum_policy) = &route.ethereum_verification_policy {
            append_canonical_u64(
                bytes,
                &format!("{prefix}.ethereum_policy.authority_epoch"),
                ethereum_policy.authority_epoch,
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.ethereum_policy.committee_root"),
                &postfiat_crypto_provider::bytes_to_hex(&ethereum_policy.committee_root.0),
            );
            append_canonical_u32(
                bytes,
                &format!("{prefix}.ethereum_policy.minimum_confirmations"),
                ethereum_policy.minimum_confirmations,
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.ethereum_policy.handoff_controller_code_hash"),
                &postfiat_crypto_provider::bytes_to_hex(
                    &ethereum_policy.handoff_controller_code_hash,
                ),
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.ethereum_policy.wrapped_navcoin_code_hash"),
                &postfiat_crypto_provider::bytes_to_hex(&ethereum_policy.wrapped_navcoin_code_hash),
            );
        }
        append_canonical_u32(
            bytes,
            &format!("{prefix}.v2.route_schema_version"),
            v2.route_schema_version,
        );
        append_canonical_u64(bytes, &format!("{prefix}.v2.route_epoch"), v2.route_epoch);
        append_canonical_str(
            bytes,
            &format!("{prefix}.v2.outbound_verification_class"),
            &v2.outbound_verification_class,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.v2.return_verification_class"),
            &v2.return_verification_class,
        );
        if let Some(sequence) = v2.funding_sequence {
            append_canonical_u64(bytes, &format!("{prefix}.v2.funding_sequence"), sequence);
        }
        let policy = &v2.primary_market_policy;
        if let Some(recipient) = &policy.spread_recipient {
            append_canonical_str(bytes, &format!("{prefix}.v2.spread_recipient"), recipient);
        }
        append_canonical_str(
            bytes,
            &format!("{prefix}.v2.policy_hash"),
            &policy.policy_hash,
        );
        append_canonical_u64(
            bytes,
            &format!("{prefix}.v2.policy_epoch"),
            policy.policy_epoch,
        );
        append_canonical_u32(
            bytes,
            &format!("{prefix}.v2.issue_multiplier_bps"),
            policy.issue_multiplier_bps,
        );
        append_canonical_u32(
            bytes,
            &format!("{prefix}.v2.redeem_multiplier_bps"),
            policy.redeem_multiplier_bps,
        );
        for (label, value) in [
            ("issue_capacity_atoms", policy.issue_capacity_atoms),
            ("redeem_capacity_atoms", policy.redeem_capacity_atoms),
            ("max_order_atoms", policy.max_order_atoms),
            ("min_order_atoms", policy.min_order_atoms),
            ("valid_from_height", policy.valid_from_height),
            ("expires_at_height", policy.expires_at_height),
            ("max_nav_age_blocks", policy.max_nav_age_blocks),
            ("pricing_nav_epoch", policy.pricing_nav_epoch),
            ("issue_capacity_used_atoms", v2.issue_capacity_used_atoms),
            ("redeem_capacity_used_atoms", v2.redeem_capacity_used_atoms),
            ("non_nav_spread_atoms", v2.non_nav_spread_atoms),
        ] {
            append_canonical_u64(bytes, &format!("{prefix}.v2.{label}"), value);
        }
        append_canonical_str(
            bytes,
            &format!("{prefix}.v2.pricing_reserve_packet_hash"),
            &policy.pricing_reserve_packet_hash,
        );
        append_canonical_usize(
            bytes,
            &format!("{prefix}.v2.active_reservation_count"),
            v2.active_reservations.len(),
        );
        for reservation in v2.active_reservations.values() {
            append_canonical_str(
                bytes,
                &format!("{prefix}.v2.reservation.id"),
                &reservation.reservation_id,
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.v2.reservation.subscriber"),
                &reservation.subscriber,
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.v2.reservation.ethereum_recipient"),
                &reservation.ethereum_recipient,
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.v2.reservation.route_epoch"),
                reservation.route_epoch,
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.v2.reservation.policy_epoch"),
                reservation.policy_epoch,
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.v2.reservation.policy_hash"),
                &reservation.policy_hash,
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.v2.reservation.mint_amount_atoms"),
                reservation.mint_amount_atoms,
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.v2.reservation.max_settlement_value_atoms"),
                reservation.max_settlement_value_atoms,
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.v2.reservation.created_at_height"),
                reservation.created_at_height,
            );
            append_canonical_u64(
                bytes,
                &format!("{prefix}.v2.reservation.expires_at_height"),
                reservation.expires_at_height,
            );
        }
        for (reservation_id, status) in &v2.terminal_reservations {
            append_canonical_str(
                bytes,
                &format!("{prefix}.v2.terminal_reservation.id"),
                reservation_id,
            );
            append_canonical_str(
                bytes,
                &format!("{prefix}.v2.terminal_reservation.status"),
                status,
            );
        }
        append_canonical_usize(
            bytes,
            &format!("{prefix}.v2.export_entitlement_count"),
            v2.export_entitlements.len(),
        );
        for entitlement in v2.export_entitlements.values() {
            for (label, value) in [
                ("id", entitlement.reservation_id.as_str()),
                ("subscriber", entitlement.subscriber.as_str()),
                (
                    "ethereum_recipient",
                    entitlement.ethereum_recipient.as_str(),
                ),
                ("policy_hash", entitlement.policy_hash.as_str()),
            ] {
                append_canonical_str(
                    bytes,
                    &format!("{prefix}.v2.export_entitlement.{label}"),
                    value,
                );
            }
            for (label, value) in [
                ("route_epoch", entitlement.route_epoch),
                ("policy_epoch", entitlement.policy_epoch),
                ("remaining_amount_atoms", entitlement.remaining_amount_atoms),
                ("expires_at_height", entitlement.expires_at_height),
            ] {
                append_canonical_u64(
                    bytes,
                    &format!("{prefix}.v2.export_entitlement.{label}"),
                    value,
                );
            }
        }
        for (nonce, owner) in &v2.redemption_nonces {
            append_canonical_str(bytes, &format!("{prefix}.v2.redemption_nonce"), nonce);
            append_canonical_str(bytes, &format!("{prefix}.v2.redemption_owner"), owner);
        }
    }

    append_canonical_usize(
        bytes,
        &format!("{prefix}.native_balance_count"),
        route.native_spendable_balances_atoms.len(),
    );
    for (wallet, amount) in &route.native_spendable_balances_atoms {
        append_canonical_str(bytes, &format!("{prefix}.native_balance.wallet"), wallet);
        append_canonical_u64(
            bytes,
            &format!("{prefix}.native_balance.amount_atoms"),
            *amount,
        );
    }
    append_canonical_usize(
        bytes,
        &format!("{prefix}.primary_subscription_nonce_count"),
        route.primary_subscription_nonces.len(),
    );
    for (nonce, wallet) in &route.primary_subscription_nonces {
        append_canonical_str(
            bytes,
            &format!("{prefix}.primary_subscription_nonce.nonce"),
            nonce,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.primary_subscription_nonce.wallet"),
            wallet,
        );
    }
    append_canonical_usize(
        bytes,
        &format!("{prefix}.export_packet_count"),
        route.export_packets.len(),
    );
    for packet in route.export_packets.values() {
        append_pftl_uniswap_export_packet(bytes, &format!("{prefix}.export_packet"), packet);
    }
    append_canonical_usize(
        bytes,
        &format!("{prefix}.export_nonce_count"),
        route.export_nonces.len(),
    );
    for (nonce, packet_hash) in &route.export_nonces {
        append_canonical_str(bytes, &format!("{prefix}.export_nonce.nonce"), nonce);
        append_canonical_str(
            bytes,
            &format!("{prefix}.export_nonce.packet_hash"),
            packet_hash,
        );
    }
    append_canonical_usize(
        bytes,
        &format!("{prefix}.return_import_count"),
        route.return_imports.len(),
    );
    for import in route.return_imports.values() {
        append_pftl_uniswap_return_import(bytes, &format!("{prefix}.return_import"), import);
    }
}

pub(super) fn append_pftl_uniswap_export_packet(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    packet: &PftlUniswapConsensusExportPacket,
) {
    append_canonical_str(bytes, &format!("{prefix}.packet_hash"), &packet.packet_hash);
    append_canonical_str(bytes, &format!("{prefix}.nonce"), &packet.nonce);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_wallet"),
        &packet.source_wallet,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.ethereum_recipient"),
        &packet.ethereum_recipient,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        packet.amount_atoms,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.source_height"),
        packet.source_height,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.destination_deadline_seconds"),
        packet.destination_deadline_seconds,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.refund_not_before_height"),
        packet.refund_not_before_height,
    );
    append_canonical_str(bytes, &format!("{prefix}.status"), &packet.status);
    if let Some(route_epoch) = packet.route_epoch {
        if let Some(settlement_value_atoms) = packet.settlement_value_atoms {
            append_canonical_u64(
                bytes,
                &format!("{prefix}.settlement_value_atoms"),
                settlement_value_atoms,
            );
        }
        if let Some(digest) = &packet.ethereum_packet_digest {
            append_canonical_str(bytes, &format!("{prefix}.ethereum_packet_digest"), digest);
        }
        if let Some(schema) = packet.ethereum_packet_schema_version {
            append_canonical_u32(
                bytes,
                &format!("{prefix}.ethereum_packet_schema_version"),
                schema,
            );
        }
        append_canonical_u64(bytes, &format!("{prefix}.route_epoch"), route_epoch);
        if let Some(policy_hash) = &packet.policy_hash {
            append_canonical_str(bytes, &format!("{prefix}.policy_hash"), policy_hash);
        }
        if let Some(reservation_id) = &packet.reservation_id {
            append_canonical_str(bytes, &format!("{prefix}.reservation_id"), reservation_id);
        }
    }
}

pub(super) fn append_pftl_uniswap_return_import(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    import: &PftlUniswapConsensusReturnImport,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.burn_event_hash"),
        &import.burn_event_hash,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.ethereum_chain_id"),
        import.ethereum_chain_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.bridge_controller"),
        &import.bridge_controller,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.wrapped_navcoin_token"),
        &import.wrapped_navcoin_token,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.native_nav_asset_id"),
        &import.native_nav_asset_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.ethereum_sender"),
        &import.ethereum_sender,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.pftl_recipient"),
        &import.pftl_recipient,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        import.amount_atoms,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.return_nonce"),
        &import.return_nonce,
    );
    append_canonical_u64(bytes, &format!("{prefix}.burn_height"), import.burn_height);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.finalized_height"),
        import.finalized_height,
    );
    append_canonical_str(bytes, &format!("{prefix}.status"), &import.status);
}

pub(super) fn append_pftl_uniswap_receipt(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    receipt: &PftlUniswapConsensusReceipt,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.receipt_hash"),
        &receipt.receipt_hash,
    );
    append_canonical_str(bytes, &format!("{prefix}.transition"), &receipt.transition);
    append_canonical_str(bytes, &format!("{prefix}.route_id"), &receipt.route_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.state_before_hash"),
        &receipt.state_before_hash,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.state_after_hash"),
        &receipt.state_after_hash,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.packet_hash"),
        receipt.packet_hash.as_deref().unwrap_or(""),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.burn_event_hash"),
        receipt.burn_event_hash.as_deref().unwrap_or(""),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.wallet"),
        receipt.wallet.as_deref().unwrap_or(""),
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.amount_atoms"),
        receipt.amount_atoms.unwrap_or(0),
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.block_height"),
        receipt.block_height,
    );
    if let Some(settlement) = &receipt.redemption_settlement {
        append_canonical_str(
            bytes,
            &format!("{prefix}.redemption_settlement.settlement_asset_id"),
            &settlement.settlement_asset_id,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.redemption_settlement.settlement_recipient"),
            &settlement.settlement_recipient,
        );
        append_canonical_u64(
            bytes,
            &format!("{prefix}.redemption_settlement.settlement_value_atoms"),
            settlement.settlement_value_atoms,
        );
        append_canonical_str(
            bytes,
            &format!("{prefix}.redemption_settlement.spread_recipient"),
            &settlement.spread_recipient,
        );
        append_canonical_u64(
            bytes,
            &format!("{prefix}.redemption_settlement.spread_value_atoms"),
            settlement.spread_value_atoms,
        );
    }
}

pub(super) fn legacy_domainless_vault_bridge_withdrawal_packet_hash(
    packet: &VaultBridgeWithdrawalPacket,
) -> String {
    let preimage = format!(
        "pftl_chain_id={}\nvault_bridge_asset_id={}\nburn_tx_id={}\nwithdrawal_id={}\nrecipient={}\namount_atoms={}\nsource_bucket_id={}\ndestination_hash={}\nfinalized_height={}\nevidence_root={}\n",
        packet.pftl_chain_id,
        packet.vault_bridge_asset_id,
        packet.burn_tx_id,
        packet.withdrawal_id,
        packet.recipient,
        packet.amount_atoms,
        packet.source_bucket_id,
        packet.destination_hash,
        packet.finalized_height,
        packet.evidence_root,
    );
    hash_hex(
        "postfiat.vault_bridge.withdrawal_packet_hash.v1",
        preimage.as_bytes(),
    )
}

pub(super) fn legacy_domainless_vault_bridge_withdrawal_packet_evm_digest(
    packet: &VaultBridgeWithdrawalPacket,
) -> Option<String> {
    let asset_id = vault_bridge_hex_bytes_exact(
        "vault_bridge_withdrawal_packet.vault_bridge_asset_id",
        &packet.vault_bridge_asset_id,
        48,
    )
    .ok()?;
    let burn_tx_id = vault_bridge_hex_bytes_exact(
        "vault_bridge_withdrawal_packet.burn_tx_id",
        &packet.burn_tx_id,
        48,
    )
    .ok()?;
    let withdrawal_id = vault_bridge_hex_bytes_exact(
        "vault_bridge_withdrawal_packet.withdrawal_id",
        &packet.withdrawal_id,
        48,
    )
    .ok()?;
    let recipient = vault_bridge_evm_address_bytes(
        "vault_bridge_withdrawal_packet.recipient",
        &packet.recipient,
    )
    .ok()?;
    let source_bucket_id = vault_bridge_hex_bytes_exact(
        "vault_bridge_withdrawal_packet.source_bucket_id",
        &packet.source_bucket_id,
        48,
    )
    .ok()?;
    let destination_hash = vault_bridge_hex_bytes_exact(
        "vault_bridge_withdrawal_packet.destination_hash",
        &packet.destination_hash,
        48,
    )
    .ok()?;
    let evidence_root = vault_bridge_hex_bytes_exact(
        "vault_bridge_withdrawal_packet.evidence_root",
        &packet.evidence_root,
        48,
    )
    .ok()?;
    let head_words = 11usize;
    let head_len = head_words.checked_mul(EVM_ABI_WORD_BYTES)?;
    let mut head = Vec::with_capacity(head_len);
    let mut tail = Vec::new();
    vault_bridge_append_abi_dynamic_bytes(
        &mut head,
        &mut tail,
        head_len,
        "postfiat.erc20_bridge.withdrawal_packet.v1".as_bytes(),
    )
    .ok()?;
    vault_bridge_append_abi_u256_u64(&mut head, packet.pftl_chain_id);
    vault_bridge_append_abi_dynamic_bytes(&mut head, &mut tail, head_len, &asset_id).ok()?;
    vault_bridge_append_abi_dynamic_bytes(&mut head, &mut tail, head_len, &burn_tx_id).ok()?;
    vault_bridge_append_abi_dynamic_bytes(&mut head, &mut tail, head_len, &withdrawal_id).ok()?;
    vault_bridge_append_abi_address(&mut head, &recipient);
    vault_bridge_append_abi_u256_u64(&mut head, packet.amount_atoms);
    vault_bridge_append_abi_dynamic_bytes(&mut head, &mut tail, head_len, &source_bucket_id)
        .ok()?;
    vault_bridge_append_abi_dynamic_bytes(&mut head, &mut tail, head_len, &destination_hash)
        .ok()?;
    vault_bridge_append_abi_u256_u64(&mut head, packet.finalized_height);
    vault_bridge_append_abi_dynamic_bytes(&mut head, &mut tail, head_len, &evidence_root).ok()?;
    let mut abi = head;
    abi.extend_from_slice(&tail);
    Some(bytes_to_hex(&vault_bridge_keccak256(&abi)))
}

pub(super) fn append_market_ops_envelope(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    envelope: &MarketOpsEnvelope,
) {
    append_canonical_u32(
        bytes,
        &format!("{prefix}.encoding_version"),
        envelope.encoding_version,
    );
    append_canonical_u64(bytes, &format!("{prefix}.chain_id"), envelope.chain_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.adapter_address"),
        &bytes_to_hex(&envelope.adapter_address),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.vault_address"),
        &bytes_to_hex(&envelope.vault_address),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.mint_controller_address"),
        &bytes_to_hex(&envelope.mint_controller_address),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.asset_id"),
        &bytes_to_hex(&envelope.asset_id),
    );
    append_canonical_u64(bytes, &format!("{prefix}.epoch"), envelope.epoch);
    append_canonical_str(
        bytes,
        &format!("{prefix}.program_id"),
        &bytes_to_hex(&envelope.program_id),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.policy_hash"),
        &bytes_to_hex(&envelope.policy_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.parameter_hash"),
        &bytes_to_hex(&envelope.parameter_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.reserve_packet_hash"),
        &bytes_to_hex(&envelope.reserve_packet_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.supply_packet_hash"),
        &bytes_to_hex(&envelope.supply_packet_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.evidence_root"),
        &bytes_to_hex(&envelope.evidence_root),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.previous_market_state_hash"),
        &bytes_to_hex(&envelope.previous_market_state_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.venue_id"),
        &bytes_to_hex(&envelope.venue_id),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.pool_config_hash"),
        &bytes_to_hex(&envelope.pool_config_hash),
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.hook_code_hash"),
        &bytes_to_hex(&envelope.hook_code_hash),
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.nav_floor_usd_e8"),
        envelope.nav_floor_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.valid_global_supply_atoms"),
        envelope.valid_global_supply_atoms,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.verified_net_assets_usd_e8"),
        envelope.verified_net_assets_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.funded_alignment_reserve_usd_e8"),
        envelope.funded_alignment_reserve_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.required_alignment_reserve_usd_e8"),
        envelope.required_alignment_reserve_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.max_reserve_deploy_usd_e8"),
        envelope.max_reserve_deploy_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.max_mint_atoms"),
        envelope.max_mint_atoms,
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.discount_trigger_bps"),
        envelope.discount_trigger_bps,
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.premium_trigger_bps"),
        envelope.premium_trigger_bps,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.data_window_start"),
        envelope.data_window_start,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.data_window_end"),
        envelope.data_window_end,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.valid_after"),
        envelope.valid_after,
    );
    append_canonical_u64(bytes, &format!("{prefix}.expires_at"), envelope.expires_at);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.cooldown_seconds"),
        envelope.cooldown_seconds,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.nonce"),
        &bytes_to_hex(&envelope.nonce),
    );
}

pub(super) fn append_market_ops_policy_inputs(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    inputs: &MarketOpsPolicyInputs,
) {
    append_canonical_u128(bytes, &format!("{prefix}.unit_scale"), inputs.unit_scale);
    append_canonical_u32(
        bytes,
        &format!("{prefix}.floor_factor_bps"),
        inputs.floor_factor_bps,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.alignment.policy_min_usd_e8"),
        inputs.alignment_params.policy_min_usd_e8,
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.alignment.min_alignment_bps"),
        inputs.alignment_params.min_alignment_bps,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.alignment.stress_repeat_factor_14d"),
        inputs.alignment_params.stress_repeat_factor_14d,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.alignment.stress_repeat_factor_90d"),
        inputs.alignment_params.stress_repeat_factor_90d,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.alignment.stale_epochs_allowed"),
        inputs.alignment_params.stale_epochs_allowed,
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.alignment.max_decay_per_epoch_bps"),
        inputs.alignment_params.max_decay_per_epoch_bps,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.previous_required_alignment_reserve_usd_e8"),
        inputs.previous_required_alignment_reserve_usd_e8,
    );
    append_u128_list(
        bytes,
        &format!("{prefix}.cost_to_restore_14d_usd_e8"),
        &inputs.cost_to_restore_14d_usd_e8,
    );
    append_u128_list(
        bytes,
        &format!("{prefix}.cost_to_restore_90d_usd_e8"),
        &inputs.cost_to_restore_90d_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.reserve_limits.available_alignment_reserve_usd_e8"),
        inputs.reserve_limits.available_alignment_reserve_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.reserve_limits.venue_policy_cap_usd_e8"),
        inputs.reserve_limits.venue_policy_cap_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.reserve_limits.depth_limited_cap_usd_e8"),
        inputs.reserve_limits.depth_limited_cap_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.reserve_limits.cooldown_limited_cap_usd_e8"),
        inputs.reserve_limits.cooldown_limited_cap_usd_e8,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.mint_limits.policy_max_mint_atoms"),
        inputs.mint_limits.policy_max_mint_atoms,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.mint_limits.venue_bid_depth_atoms"),
        inputs.mint_limits.venue_bid_depth_atoms,
    );
    append_canonical_u128(
        bytes,
        &format!("{prefix}.mint_limits.cooldown_mint_atoms"),
        inputs.mint_limits.cooldown_mint_atoms,
    );
    append_market_ops_observations(
        bytes,
        &format!("{prefix}.discount_observation"),
        &inputs.discount_observations,
    );
    append_market_ops_observations(
        bytes,
        &format!("{prefix}.premium_observation"),
        &inputs.premium_observations,
    );
}

pub(super) fn append_u128_list(bytes: &mut impl CanonicalSink, prefix: &str, values: &[u128]) {
    append_canonical_usize(bytes, &format!("{prefix}.count"), values.len());
    for (index, value) in values.iter().enumerate() {
        append_canonical_u128(bytes, &format!("{prefix}.{index}"), *value);
    }
}

pub(super) fn append_market_ops_observations(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    observations: &[MarketOpsVenueObservation],
) {
    append_canonical_usize(bytes, &format!("{prefix}.count"), observations.len());
    for (index, observation) in observations.iter().enumerate() {
        append_canonical_u64(
            bytes,
            &format!("{prefix}.{index}.dt_seconds"),
            observation.dt_seconds,
        );
        append_canonical_u128(
            bytes,
            &format!("{prefix}.{index}.price_usd_e8"),
            observation.price_usd_e8,
        );
        append_canonical_u128(
            bytes,
            &format!("{prefix}.{index}.volume_usd_e8"),
            observation.volume_usd_e8,
        );
    }
}

pub(super) fn append_owned_object(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    object: &OwnedObject,
) {
    append_canonical_str(bytes, &format!("{prefix}.id"), &object.id);
    append_canonical_u64(bytes, &format!("{prefix}.version"), object.version);
    append_canonical_str(
        bytes,
        &format!("{prefix}.owner_pubkey_hex"),
        &object.owner_pubkey_hex,
    );
    if let Some(address) = &object.owner_address {
        append_canonical_str(bytes, &format!("{prefix}.owner_address"), address);
    }
    append_canonical_u64(bytes, &format!("{prefix}.value"), object.value);
    append_canonical_str(bytes, &format!("{prefix}.asset"), &object.asset);
}

pub(super) fn append_nav_redemption(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    redemption: &NavRedemption,
) {
    append_creation_intent(bytes, prefix, redemption.creation_intent.as_ref());
    append_canonical_str(
        bytes,
        &format!("{prefix}.redemption_id"),
        &redemption.redemption_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.owner"), &redemption.owner);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.owner_sequence"),
        redemption.owner_sequence,
    );
    append_canonical_str(bytes, &format!("{prefix}.issuer"), &redemption.issuer);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &redemption.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.amount"), redemption.amount);
    append_canonical_u64(bytes, &format!("{prefix}.epoch"), redemption.epoch);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.nav_per_unit"),
        redemption.nav_per_unit,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.reserve_packet_hash"),
        &redemption.reserve_packet_hash,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.redemption_claim"),
        redemption.redemption_claim,
    );
    append_canonical_str(bytes, &format!("{prefix}.state"), &redemption.state);
}

pub(super) fn append_shielded_note(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    note: &ShieldedNote,
) {
    append_canonical_str(bytes, &format!("{prefix}.note_id"), &note.note_id);
    append_canonical_str(bytes, &format!("{prefix}.commitment"), &note.commitment);
    append_canonical_u64(bytes, &format!("{prefix}.position"), note.position);
    append_canonical_str(bytes, &format!("{prefix}.owner"), &note.owner);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &note.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.value"), note.value);
    append_canonical_str(bytes, &format!("{prefix}.rho"), &note.rho);
    append_canonical_str(bytes, &format!("{prefix}.memo"), &note.memo);
    append_canonical_str(bytes, &format!("{prefix}.created_by"), &note.created_by);
}

pub(super) fn append_turnstile_event(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    event: &TurnstileEvent,
) {
    append_canonical_str(bytes, &format!("{prefix}.event_id"), &event.event_id);
    append_canonical_str(bytes, &format!("{prefix}.kind"), &event.kind);
    append_canonical_str(bytes, &format!("{prefix}.owner"), &event.owner);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &event.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.amount"), event.amount);
    append_canonical_str(bytes, &format!("{prefix}.note_id"), &event.note_id);
    append_canonical_str(bytes, &format!("{prefix}.source_pool"), &event.source_pool);
    append_canonical_str(bytes, &format!("{prefix}.target_pool"), &event.target_pool);
}

pub(super) fn append_orchard_pool_state(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    orchard: &OrchardPoolState,
) {
    append_canonical_str(bytes, &format!("{prefix}.pool_id"), &orchard.pool_id);
    append_sorted_strings(bytes, &format!("{prefix}.nullifier"), &orchard.nullifiers);
    append_string_list(
        bytes,
        &format!("{prefix}.output_commitment"),
        &orchard.output_commitments,
    );
    append_canonical_usize(
        bytes,
        &format!("{prefix}.encrypted_output_count"),
        orchard.encrypted_outputs.len(),
    );
    for output in &orchard.encrypted_outputs {
        append_orchard_encrypted_output(bytes, &format!("{prefix}.encrypted_output"), output);
    }
    let mut asset_records = orchard.asset_commitment_records.iter().collect::<Vec<_>>();
    asset_records.sort_by(|left, right| left.output_commitment.cmp(&right.output_commitment));
    append_canonical_usize(
        bytes,
        &format!("{prefix}.asset_commitment_record_count"),
        asset_records.len(),
    );
    for record in asset_records {
        append_orchard_asset_commitment_record(
            bytes,
            &format!("{prefix}.asset_commitment_record"),
            record,
        );
    }
    let mut asset_orchard_outputs = orchard.asset_orchard_outputs.iter().collect::<Vec<_>>();
    asset_orchard_outputs
        .sort_by(|left, right| left.output_commitment.cmp(&right.output_commitment));
    append_canonical_usize(
        bytes,
        &format!("{prefix}.asset_orchard_output_count"),
        asset_orchard_outputs.len(),
    );
    for record in asset_orchard_outputs {
        append_asset_orchard_encrypted_output_record(
            bytes,
            &format!("{prefix}.asset_orchard_output"),
            record,
        );
    }
    let mut asset_orchard_balances = orchard.asset_orchard_balances.iter().collect::<Vec<_>>();
    asset_orchard_balances.sort_by(|left, right| left.asset_id.cmp(&right.asset_id));
    append_canonical_usize(
        bytes,
        &format!("{prefix}.asset_orchard_balance_count"),
        asset_orchard_balances.len(),
    );
    for balance in asset_orchard_balances {
        append_asset_orchard_asset_balance(
            bytes,
            &format!("{prefix}.asset_orchard_balance"),
            balance,
        );
    }
    append_canonical_usize(
        bytes,
        &format!("{prefix}.root_history_count"),
        orchard.root_history.len(),
    );
    for record in &orchard.root_history {
        append_orchard_root_record(bytes, &format!("{prefix}.root_history"), record);
    }
    append_string_list(
        bytes,
        &format!("{prefix}.accepted_anchor"),
        &orchard.accepted_anchors,
    );
    append_canonical_i64(
        bytes,
        &format!("{prefix}.value_balance_total"),
        orchard.value_balance_total,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.turnstile_deposit_total"),
        orchard.turnstile_deposit_total,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.fee_burn_total"),
        orchard.fee_burn_total,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.withdraw_total"),
        orchard.withdraw_total,
    );
}

pub(super) fn append_orchard_root_record(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    record: &OrchardRootRecord,
) {
    append_canonical_str(bytes, &format!("{prefix}.root"), &record.root);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.output_count"),
        record.output_count,
    );
}

pub(super) fn append_orchard_encrypted_output(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    output: &OrchardEncryptedOutputRecord,
) {
    append_canonical_str(bytes, &format!("{prefix}.cmx"), &output.cmx);
    append_canonical_str(bytes, &format!("{prefix}.epk"), &output.epk);
    append_canonical_str(
        bytes,
        &format!("{prefix}.enc_ciphertext"),
        &output.enc_ciphertext,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.out_ciphertext"),
        &output.out_ciphertext,
    );
    append_option_str(
        bytes,
        &format!("{prefix}.compact_ciphertext"),
        &output.compact_ciphertext,
    );
}

pub(super) fn append_orchard_asset_commitment_record(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    record: &OrchardAssetCommitmentRecord,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.output_commitment"),
        &record.output_commitment,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.asset_commitment"),
        &record.asset_commitment,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.value_commitment"),
        &record.value_commitment,
    );
}

pub(super) fn append_asset_orchard_encrypted_output_record(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    record: &AssetOrchardEncryptedOutputRecord,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.output_commitment"),
        &record.output_commitment,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.encrypted_output"),
        &record.encrypted_output,
    );
}

pub(super) fn append_asset_orchard_asset_balance(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    balance: &AssetOrchardAssetBalance,
) {
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &balance.asset_id);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.ingress_total"),
        balance.ingress_total,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.egress_total"),
        balance.egress_total,
    );
    append_canonical_u64(bytes, &format!("{prefix}.live_total"), balance.live_total);
}

pub(super) fn append_bridge_domain(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    domain: &BridgeDomain,
) {
    append_canonical_str(bytes, &format!("{prefix}.domain_id"), &domain.domain_id);
    append_canonical_str(bytes, &format!("{prefix}.name"), &domain.name);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_chain"),
        &domain.source_chain,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.target_chain"),
        &domain.target_chain,
    );
    append_canonical_str(bytes, &format!("{prefix}.bridge_id"), &domain.bridge_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.door_account"),
        &domain.door_account,
    );
    append_canonical_u64(bytes, &format!("{prefix}.inbound_cap"), domain.inbound_cap);
    append_canonical_u64(
        bytes,
        &format!("{prefix}.outbound_cap"),
        domain.outbound_cap,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.inbound_used"),
        domain.inbound_used,
    );
    append_canonical_u64(
        bytes,
        &format!("{prefix}.outbound_used"),
        domain.outbound_used,
    );
    append_canonical_bool(bytes, &format!("{prefix}.paused"), domain.paused);
}

pub(super) fn append_bridge_transfer(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    transfer: &BridgeTransfer,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.transfer_id"),
        &transfer.transfer_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.domain_id"), &transfer.domain_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.source_chain"),
        &transfer.source_chain,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.target_chain"),
        &transfer.target_chain,
    );
    append_canonical_str(bytes, &format!("{prefix}.bridge_id"), &transfer.bridge_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.door_account"),
        &transfer.door_account,
    );
    append_canonical_str(bytes, &format!("{prefix}.direction"), &transfer.direction);
    append_canonical_str(bytes, &format!("{prefix}.from"), &transfer.from);
    append_canonical_str(bytes, &format!("{prefix}.to"), &transfer.to);
    append_canonical_str(bytes, &format!("{prefix}.asset_id"), &transfer.asset_id);
    append_canonical_u64(bytes, &format!("{prefix}.amount"), transfer.amount);
    append_canonical_str(bytes, &format!("{prefix}.witness_id"), &transfer.witness_id);
    append_canonical_u32(
        bytes,
        &format!("{prefix}.witness_epoch"),
        transfer.witness_epoch,
    );
    append_canonical_bool(
        bytes,
        &format!("{prefix}.witness_attestation.present"),
        transfer.witness_attestation.is_some(),
    );
    if let Some(attestation) = &transfer.witness_attestation {
        append_bridge_witness_attestation(
            bytes,
            &format!("{prefix}.witness_attestation"),
            attestation,
        );
    }
    append_canonical_u64(bytes, &format!("{prefix}.sequence"), transfer.sequence);
}

pub(super) fn append_bridge_witness_attestation(
    bytes: &mut impl CanonicalSink,
    prefix: &str,
    attestation: &BridgeWitnessAttestation,
) {
    append_canonical_str(
        bytes,
        &format!("{prefix}.attestation_id"),
        &attestation.attestation_id,
    );
    append_canonical_str(bytes, &format!("{prefix}.chain_id"), &attestation.chain_id);
    append_canonical_str(
        bytes,
        &format!("{prefix}.genesis_hash"),
        &attestation.genesis_hash,
    );
    append_canonical_u32(
        bytes,
        &format!("{prefix}.protocol_version"),
        attestation.protocol_version,
    );
    append_canonical_str(bytes, &format!("{prefix}.signer"), &attestation.signer);
    append_canonical_str(
        bytes,
        &format!("{prefix}.algorithm_id"),
        &attestation.algorithm_id,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.public_key_hex"),
        &attestation.public_key_hex,
    );
    append_canonical_str(
        bytes,
        &format!("{prefix}.signature_hex"),
        &attestation.signature_hex,
    );
}

pub(super) fn append_string_list(bytes: &mut impl CanonicalSink, label: &str, values: &[String]) {
    append_canonical_usize(bytes, &format!("{label}_count"), values.len());
    for value in values {
        append_canonical_str(bytes, label, value);
    }
}

pub(super) fn append_canonical_bytes_commitment(
    bytes: &mut impl CanonicalSink,
    label: &str,
    value: &[u8],
) {
    append_canonical_usize(bytes, &format!("{label}.len"), value.len());
    append_canonical_str(
        bytes,
        &format!("{label}.sha3_384"),
        &hash_hex("postfiat.state-root.bytes.v1", value),
    );
}

pub(super) fn append_option_str(
    bytes: &mut impl CanonicalSink,
    label: &str,
    value: &Option<String>,
) {
    append_canonical_bool(bytes, &format!("{label}.present"), value.is_some());
    if let Some(value) = value {
        append_canonical_str(bytes, label, value);
    }
}

pub(super) fn append_option_u64(bytes: &mut impl CanonicalSink, label: &str, value: Option<u64>) {
    append_canonical_bool(bytes, &format!("{label}.present"), value.is_some());
    if let Some(value) = value {
        append_canonical_u64(bytes, label, value);
    }
}

pub(super) fn append_canonical_str(bytes: &mut impl CanonicalSink, label: &str, value: &str) {
    bytes.write_bytes(label.as_bytes());
    bytes.write_bytes(b"=");
    bytes.decimal(value.len() as u128);
    bytes.write_bytes(b":");
    bytes.write_bytes(value.as_bytes());
    bytes.write_bytes(b"\n");
}

pub(super) fn append_canonical_bool(bytes: &mut impl CanonicalSink, label: &str, value: bool) {
    bytes.write_bytes(label.as_bytes());
    bytes.write_bytes(b"=");
    bytes.write_bytes(if value { b"true" } else { b"false" });
    bytes.write_bytes(b"\n");
}

pub(super) fn append_canonical_u64(bytes: &mut impl CanonicalSink, label: &str, value: u64) {
    bytes.write_bytes(label.as_bytes());
    bytes.write_bytes(b"=");
    bytes.decimal(value as u128);
    bytes.write_bytes(b"\n");
}

pub(super) fn append_canonical_u128(bytes: &mut impl CanonicalSink, label: &str, value: u128) {
    bytes.write_bytes(label.as_bytes());
    bytes.write_bytes(b"=");
    bytes.decimal(value);
    bytes.write_bytes(b"\n");
}

pub(super) fn append_canonical_u32(bytes: &mut impl CanonicalSink, label: &str, value: u32) {
    append_canonical_u64(bytes, label, value as u64);
}

pub(super) fn append_canonical_u8(bytes: &mut impl CanonicalSink, label: &str, value: u8) {
    append_canonical_u64(bytes, label, value as u64);
}

pub(super) fn append_canonical_usize(bytes: &mut impl CanonicalSink, label: &str, value: usize) {
    append_canonical_u64(bytes, label, value as u64);
}

pub(super) fn append_canonical_i64(bytes: &mut impl CanonicalSink, label: &str, value: i64) {
    bytes.write_bytes(label.as_bytes());
    bytes.write_bytes(b"=");
    if value < 0 {
        bytes.write_bytes(b"-");
    }
    bytes.decimal(value.unsigned_abs() as u128);
    bytes.write_bytes(b"\n");
}

#[cfg(test)]
mod source_settlement_commitment_tests {
    use super::*;
    #[test]
    fn source_custody_is_committed_and_empty_state_preserves_legacy_bytes() {
        fn encoded(ledger: &LedgerState) -> Vec<u8> {
            let mut bytes = Vec::new();
            append_ledger_state(
                &mut bytes, ledger, true, true, false, false, true, false, false,
            )
            .unwrap();
            bytes
        }
        let mut ledger = LedgerState::new(Vec::new());
        let legacy = encoded(&ledger);
        assert!(!serde_json::to_value(&ledger)
            .unwrap()
            .as_object()
            .unwrap()
            .contains_key("pftl_uniswap_source_custody"));
        let row = postfiat_types::PftlUniswapSourceCustody {
            principal_by_height: Default::default(),
            last_principal_update_height: 0,
            route_id: "route".to_string(),
            asset_id: "11".repeat(48),
            enabled_for_issue: true,
            principal_atoms: 100,
            spread_atoms: 2,
            reservation_escrows: Default::default(),
        };
        ledger.pftl_uniswap_source_custody.push(row.clone());
        let approved = encoded(&ledger);
        assert_ne!(approved, legacy);
        let old = format!(
            r#"{{"route_id":"route","asset_id":"{}","enabled_for_issue":true,"principal_atoms":100,"spread_atoms":2}}"#,
            row.asset_id
        );
        assert_eq!(
            serde_json::from_str::<postfiat_types::PftlUniswapSourceCustody>(&old).unwrap(),
            row
        );
        assert_eq!(serde_json::to_string(&row).unwrap(), old);
        ledger.pftl_uniswap_source_custody[0].last_principal_update_height = 960;
        ledger.pftl_uniswap_source_custody[0]
            .principal_by_height
            .insert(950, 1);
        let at_950 = encoded(&ledger);
        ledger.pftl_uniswap_source_custody[0].principal_by_height = [(951, 1)].into();
        assert_ne!(encoded(&ledger), at_950);
        ledger.pftl_uniswap_source_custody[0] = row.clone();
        ledger.pftl_uniswap_source_custody[0].enabled_for_issue = false;
        assert_ne!(encoded(&ledger), approved);
        ledger.pftl_uniswap_source_custody[0] = row.clone();
        ledger.pftl_uniswap_source_custody[0].principal_atoms += 1;
        assert_ne!(encoded(&ledger), approved);
        ledger.pftl_uniswap_source_custody[0] = row.clone();
        ledger.pftl_uniswap_source_custody[0].spread_atoms += 1;
        assert_ne!(encoded(&ledger), approved);
        ledger.pftl_uniswap_source_custody[0] = row.clone();
        ledger.pftl_uniswap_source_custody[0]
            .reservation_escrows
            .insert("aa".repeat(48), 10);
        assert_ne!(encoded(&ledger), approved);
        ledger.pftl_uniswap_source_custody.clear();
        assert_eq!(encoded(&ledger), legacy);
        let key = "11".repeat(48);
        ledger.nav_flow.insert(key.clone(), Default::default());
        let opening = encoded(&ledger);
        assert_ne!(opening, legacy);
        ledger.nav_flow.get_mut(&key).unwrap().counters.debit = 1u128 << 64;
        assert_ne!(opening, encoded(&ledger));
        ledger.nav_flow.clear();
        ledger.nav_cutoff.insert(key.clone(), Default::default());
        assert_ne!(legacy, encoded(&ledger));
        ledger.nav_cutoff.clear();
        assert_eq!(encoded(&ledger), legacy);
        let mut allocation = VaultBridgeAllocation::new(
            "chain",
            &key,
            &key,
            &key,
            10,
            postfiat_types::VAULT_BRIDGE_ALLOCATION_PURPOSE_NAV_SUBSCRIPTION,
            "consumer",
            900,
        )
        .unwrap();
        allocation.retired_at_height = 910;
        ledger.vault_bridge_allocations.push(allocation);
        let undated = encoded(&ledger);
        ledger.vault_bridge_allocations[0].released_atoms = 2;
        assert_eq!(encoded(&ledger), undated);
        ledger.vault_bridge_allocations[0].last_release_height = 960;
        let dated = encoded(&ledger);
        assert_ne!(dated, undated);
        ledger.vault_bridge_allocations[0].released_atoms = 3;
        assert_ne!(dated, encoded(&ledger));
    }
}

#[cfg(test)]
mod account_flags_commitment_tests {
    use super::*;

    fn encoded(ledger: &LedgerState) -> Vec<u8> {
        let mut bytes = Vec::new();
        append_ledger_state(
            &mut bytes, ledger, true, true, false, false, true, false, false,
        )
        .unwrap();
        bytes
    }

    #[test]
    fn zero_account_flags_preserve_legacy_bytes_and_set_flags_are_committed() {
        let mut ledger = LedgerState::new(vec![Account::new("pf-exchange", 100, None)]);
        let legacy = encoded(&ledger);
        let legacy_text = String::from_utf8(legacy.clone()).unwrap();
        assert!(!legacy_text.contains("flags"));
        assert!(!serde_json::to_string(&ledger.accounts[0])
            .unwrap()
            .contains("flags"));

        ledger.accounts[0].flags = postfiat_types::ACCOUNT_FLAG_REQUIRE_MEMO;
        let flagged = encoded(&ledger);
        assert_ne!(flagged, legacy);
        assert!(String::from_utf8(flagged)
            .unwrap()
            .contains("ledger.account.flags=1\n"));

        ledger.accounts[0].flags = 0;
        assert_eq!(encoded(&ledger), legacy);
    }
}

#[cfg(test)]
mod streaming_tests {
    use super::*;
    use postfiat_storage::OrderedHistoryCommitment;

    #[test]
    fn streaming_roots_match_buffered_canonical_order() -> io::Result<()> {
        let governance = GovernanceState::new(4);
        let ledger = LedgerState::new(vec![
            Account::new("pf-b", 10, None),
            Account::new("pf-a", u64::MAX, None),
        ]);
        let mut shielded = ShieldedState::empty();
        shielded.next_note_position = 3;
        let mut bridge = BridgeState::empty();
        for (position, id) in [(0, "b"), (0, "c"), (2, "a")] {
            shielded.notes.push(ShieldedNote {
                note_id: id.into(),
                position,
                commitment: "commit".into(),
                owner: "owner".into(),
                asset_id: "PFT".into(),
                value: 9,
                rho: "rho".into(),
                memo: "test\nλ".into(),
                created_by: "sender".into(),
            });
        }
        for id in ["a", "b", "c"] {
            shielded.nullifiers.push(id.repeat(96));
            shielded.turnstile_events.push(TurnstileEvent {
                event_id: id.into(),
                kind: "deposit".into(),
                owner: "owner".into(),
                asset_id: "PFT".into(),
                amount: 9,
                note_id: id.into(),
                source_pool: "source".into(),
                target_pool: "target".into(),
            });
            bridge.replay_cache.push(id.into());
        }

        // Construct the former buffered suffix explicitly from canonical rows.
        let mut suffix = Vec::new();
        append_canonical_u64(&mut suffix, "shielded.next_note_position", 3);
        append_canonical_usize(&mut suffix, "shielded.note_count", 3);
        for row in &shielded.notes {
            append_shielded_note(&mut suffix, "shielded.note", row);
        }
        append_string_list(&mut suffix, "shielded.nullifier", &shielded.nullifiers);
        append_canonical_usize(&mut suffix, "shielded.turnstile_event_count", 3);
        for row in &shielded.turnstile_events {
            append_turnstile_event(&mut suffix, "shielded.turnstile_event", row);
        }
        append_canonical_bool(&mut suffix, "shielded.orchard.present", false);
        append_bridge_state(&mut suffix, &bridge);
        let batches = vec!["ab".repeat(48)];
        for version in [1, 2, 3] {
            let mut genesis = Genesis::new_with_validator_count("streaming-root", 4);
            genesis.replicated_state_v2_activation_height = Some(1);
            genesis.ordered_history_v2_activation_height = Some(1);
            if version == 3 {
                genesis.root_account_hash =
                    Some(postfiat_types::root_accounts::ChainHash::Sha3_384);
                genesis.replicated_state_v2_activation_height = Some(0);
                genesis.ledger_engine_activation_height = Some(1);
                genesis.ledger_engine_row_version = Some(1);
            }
            let hash = genesis_hash(&genesis);
            let history = OrderedHistoryCommitment::genesis(
                &genesis.chain_id,
                &hash,
                genesis.protocol_version,
            )?
            .append(&batches[0])?;
            let wrapped = (version == 3).then_some([0x5a; 48]);
            let mut reference = Vec::new();
            append_canonical_str(&mut reference, "chain_id", &genesis.chain_id);
            append_canonical_str(&mut reference, "genesis_hash", &hash);
            append_canonical_u32(&mut reference, "protocol_version", genesis.protocol_version);
            append_governance_state(&mut reference, &governance);
            if let Some(root) = &wrapped {
                append_canonical_bytes_commitment(&mut reference, "ledger_engine_root", root);
            } else {
                append_ledger_state(
                    &mut reference,
                    &ledger,
                    true,
                    true,
                    false,
                    false,
                    true,
                    false,
                    false,
                )?;
            }
            if version == 1 {
                append_string_list(&mut reference, "ordered_batch", &batches);
            } else {
                append_canonical_str(&mut reference, "ordered_history_schema", &history.schema);
                append_canonical_u64(&mut reference, "ordered_history_count", history.count);
                append_canonical_str(
                    &mut reference,
                    "ordered_history_accumulator",
                    &history.accumulator,
                );
            }
            reference.extend_from_slice(&suffix);
            let expected = hash_hex(&format!("postfiat.replicated_state.v{version}"), &reference);
            for _ in 0..2 {
                let actual = if version == 1 {
                    replicated_state_root(
                        &genesis,
                        &governance,
                        &ledger,
                        &batches,
                        &shielded,
                        &bridge,
                    )?
                } else {
                    ordered_history_state_root(
                        &genesis,
                        &governance,
                        &ledger,
                        &history,
                        &shielded,
                        &bridge,
                        wrapped.as_ref(),
                    )?
                };
                assert_eq!(actual, expected, "v{version}");
                shielded.notes.reverse();
                shielded.turnstile_events.reverse();
                shielded.nullifiers.reverse();
                bridge.replay_cache.reverse();
            }
        }
        Ok(())
    }

    #[test]
    fn decimal_encoding_matches_text_at_integer_limits() {
        let mut bytes = Vec::new();
        append_canonical_i64(&mut bytes, "lo", i64::MIN);
        append_canonical_u128(&mut bytes, "hi", u128::MAX);
        assert_eq!(
            bytes,
            format!("lo={}\nhi={}\n", i64::MIN, u128::MAX).as_bytes()
        );
    }
}
