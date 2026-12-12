use super::*;

const STORAGE_VOTE_BLOCKED_AMBIGUOUS_LOCAL_STATE: &str =
    "storage_vote_blocked_ambiguous_local_state";

fn vote_blocked(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{STORAGE_VOTE_BLOCKED_AMBIGUOUS_LOCAL_STATE}: {error}"),
    )
}

/// Fail before any vote lock or signature when the activated transactional
/// store is absent, unreadable, stale, or bound to a different parent.
pub(crate) fn require_unambiguous_storage_for_vote(
    data_dir: &Path,
    vote_height: u64,
    expected_parent_hash: Option<&str>,
) -> io::Result<()> {
    let store = NodeStore::new(data_dir);
    let genesis = store.read_genesis().map_err(vote_blocked)?;
    crate::state_commitment::require_validator_ledger_profile(&genesis).map_err(vote_blocked)?;
    let governance = store.read_governance().map_err(vote_blocked)?;
    let Some(activation_height) =
        effective_storage_commitment_activation_height(&genesis, &governance)
    else {
        return Ok(());
    };
    if vote_height < activation_height {
        return Ok(());
    }

    let expected_finalized_height = vote_height
        .checked_sub(1)
        .ok_or_else(|| vote_blocked("activated storage vote height cannot be zero"))?;
    let backend_mode = store.storage_backend_mode().map_err(vote_blocked)?;
    if !backend_mode.is_transactional() {
        let tip = store.read_chain_tip().map_err(vote_blocked)?;
        if tip.height != expected_finalized_height
            || expected_parent_hash.is_some_and(|expected| tip.block_hash != expected)
        {
            return Err(vote_blocked(
                "selected JSONL backend does not match the exact vote parent",
            ));
        }
        let commitment = store
            .backend_ordered_history_commitment()
            .map_err(vote_blocked)?;
        if commitment.count != tip.ordered_batch_count {
            return Err(vote_blocked(
                "selected JSONL ordered-history commitment conflicts with the vote parent",
            ));
        }
        if current_replicated_state_root(&store, &genesis).map_err(vote_blocked)? != tip.state_root
        {
            return Err(vote_blocked(
                "selected JSONL current state conflicts with the vote parent",
            ));
        }
        read_validator_registry_file(&store.data_dir().join(VALIDATOR_REGISTRY_FILE))
            .map_err(vote_blocked)?;
        return Ok(());
    }

    if !store
        .transactional_storage_configured()
        .map_err(vote_blocked)?
    {
        return Err(vote_blocked(
            "activated transactional store or generation pointer is missing",
        ));
    }
    let transactional = store.transactional_store().map_err(vote_blocked)?;
    let snapshot = transactional.read_snapshot().map_err(vote_blocked)?;
    let meta = snapshot.meta().clone();
    let expected_genesis_hash = genesis_hash(&genesis);
    if meta.chain_id != genesis.chain_id
        || meta.genesis_hash != expected_genesis_hash
        || meta.protocol_version != genesis.protocol_version
        || meta.scheduled_activation_height != Some(activation_height)
        || meta.last_full_verification_height.is_none()
        || meta.finalized_height != expected_finalized_height
        || expected_parent_hash.is_some_and(|expected| meta.finalized_block_hash != expected)
    {
        return Err(vote_blocked(
            "activated transactional store does not match the exact vote parent",
        ));
    }

    let parent = if expected_finalized_height > meta.history_base_height {
        let parent = snapshot
            .block(expected_finalized_height)
            .map_err(vote_blocked)?
            .ok_or_else(|| vote_blocked("activated transactional parent block is missing"))?;
        if parent.header.block_hash != meta.finalized_block_hash
            || parent.header.state_root != meta.finalized_state_root
        {
            return Err(vote_blocked(
                "activated transactional parent block conflicts with metadata",
            ));
        }
        let last_ordered = snapshot
            .ordered_batch_by_ordinal(meta.ordered_batch_count)
            .map_err(vote_blocked)?
            .ok_or_else(|| vote_blocked("activated transactional ordered tip is missing"))?;
        if last_ordered != parent.header.batch_id {
            return Err(vote_blocked(
                "activated transactional ordered tip conflicts with the parent block",
            ));
        }
        Some(parent)
    } else {
        None
    };
    let registry_raw = snapshot
        .current_state_raw("validator_registry")
        .map_err(vote_blocked)?;
    let durable_governance: Option<GovernanceState> =
        snapshot.current_state("governance").map_err(vote_blocked)?;
    let shielded: Option<ShieldedState> =
        snapshot.current_state("shielded").map_err(vote_blocked)?;
    let bridge: Option<BridgeState> = snapshot.current_state("bridge").map_err(vote_blocked)?;
    #[cfg(feature = "keyed-ledger")]
    if genesis.ledger_engine_activation_height.is_some() {
        drop(snapshot);
        crate::keyed_ledger::runtime::parent(&store, &genesis).map_err(vote_blocked)?;
        if registry_raw.is_none() {
            return Err(vote_blocked("engine vote parent has no validator registry"));
        }
        if durable_governance.is_none() || shielded.is_none() || bridge.is_none() {
            return Err(vote_blocked(
                "activated transactional current state is incomplete",
            ));
        }
        if transactional.conflicts_with_cached_vote_parent(
            &meta,
            parent.as_ref(),
            None,
            durable_governance.as_ref(),
            shielded.as_ref(),
            bridge.as_ref(),
            registry_raw.as_deref(),
        ) {
            return Err(vote_blocked(
                "cached vote parent differs from the authenticated transactional snapshot",
            ));
        }
        return Ok(());
    }
    let ledger: Option<LedgerState> = snapshot.current_state("ledger").map_err(vote_blocked)?;
    drop(snapshot);
    if ledger
        .as_ref()
        .is_some_and(|durable| transactional.conflicts_with_cached_ledger(&meta, durable))
    {
        return Err(vote_blocked(
            "cached ledger differs from the authenticated vote parent ledger",
        ));
    }
    if transactional.conflicts_with_cached_vote_parent(
        &meta,
        parent.as_ref(),
        ledger.as_ref(),
        durable_governance.as_ref(),
        shielded.as_ref(),
        bridge.as_ref(),
        registry_raw.as_deref(),
    ) {
        return Err(vote_blocked(
            "cached state differs from the authenticated vote parent snapshot",
        ));
    }
    if ledger.is_none()
        || durable_governance.is_none()
        || shielded.is_none()
        || bridge.is_none()
        || registry_raw.is_none()
    {
        return Err(vote_blocked(
            "activated transactional current state is incomplete",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vote_guard_blocks_when_governance_row_corrupted_after_warm_commit() {
        let dir = tempfile::tempdir().expect("tempdir");
        init_consensus_v2(InitConsensusV2Options {
            data_dir: dir.path().to_path_buf(),
            chain_id: "postfiat-vote-guard-tamper".to_string(),
            node_id: "validator-0".to_string(),
            validator_count: 1,
            activation_height: 1,
            storage_activation_height: Some(1),
        })
        .expect("init node");
        let store = NodeStore::new(dir.path());
        // Hold the shared transactional store open so BlockReads stays warm.
        let held = store.transactional_store().expect("open transactional");
        assert!(held.governance().expect("warm governance").is_some());
        assert!(held.shielded().expect("warm shielded").is_some());
        assert!(held.bridge().expect("warm bridge").is_some());
        assert!(held
            .current_state_raw("validator_registry")
            .expect("warm registry")
            .is_some());

        require_unambiguous_storage_for_vote(dir.path(), 1, Some("genesis"))
            .expect("uncorrupted parent passes vote guard");

        // Corrupt the on-disk governance row MAC in redb while `held` stays warm.
        held.corrupt_current_state_for_test("governance")
            .expect("corrupt governance row");

        let error = require_unambiguous_storage_for_vote(dir.path(), 1, Some("genesis"))
            .expect_err("corrupted governance row must block voting even with warm BlockReads");
        assert!(
            error
                .to_string()
                .contains(STORAGE_VOTE_BLOCKED_AMBIGUOUS_LOCAL_STATE),
            "unexpected vote guard error: {error}"
        );
    }

    #[cfg(feature = "keyed-ledger")]
    #[test]
    fn engine_vote_guard_blocks_when_governance_row_corrupted_after_warm_catch_up() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut genesis = Genesis::new("postfiat-engine-vote-guard-tamper");
        genesis.ordered_history_v2_activation_height = Some(1);
        genesis.replicated_state_v2_activation_height = Some(1);
        genesis.ledger_engine_row_version = Some(1);
        genesis.ledger_engine_activation_height = Some(1);
        init_with_genesis(dir.path().to_path_buf(), "validator-0".to_string(), genesis)
            .expect("init engine node");
        let store = NodeStore::new(dir.path());
        // Hold the shared transactional store open so both BlockReads and
        // keyed_ledger::runtime::last_verified_tip stay warm across votes.
        let held = store.transactional_store().expect("open transactional");
        require_unambiguous_storage_for_vote(dir.path(), 1, Some("genesis"))
            .expect("initial engine vote guard check warms runtime");
        require_unambiguous_storage_for_vote(dir.path(), 1, Some("genesis"))
            .expect("warm engine vote guard check passes before corruption");

        // Corrupt the on-disk governance row MAC in redb while runtime stays warm.
        held.corrupt_current_state_for_test("governance")
            .expect("corrupt governance row");

        let error = require_unambiguous_storage_for_vote(dir.path(), 1, Some("genesis"))
            .expect_err(
                "corrupted governance row must block engine voting even after warm catch_up",
            );
        assert!(
            error
                .to_string()
                .contains(STORAGE_VOTE_BLOCKED_AMBIGUOUS_LOCAL_STATE),
            "unexpected engine vote guard error: {error}"
        );
    }
}
