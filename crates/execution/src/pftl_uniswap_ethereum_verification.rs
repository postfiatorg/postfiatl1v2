use postfiat_bridge::{
    decode_packet_cancelled_event, decode_packet_consumed_event, decode_packet_consumed_event_v2,
    decode_return_burned_event, decode_return_burned_event_v2, ethereum_keccak256,
    verify_ethereum_checkpoint_certificate, verify_ethereum_receipt_log,
};
use postfiat_crypto_provider::hex_to_bytes;
use postfiat_types::{
    EthereumExternalEventProofV1, EthereumRouteVerificationPolicyV1, FastSwapCommitteeV1,
    FastSwapOpaqueHashV1, Genesis, LedgerState, PftlUniswapConsensusExportPacket,
    PftlUniswapConsensusRouteState, PftlUniswapDestinationConsumeOperation,
    PftlUniswapRefundSourceOperation, PftlUniswapReturnImportOperation,
    PftlUniswapRouteInitOperation, PftlUniswapRouteInitV2Operation,
};

type ExecutionError = (&'static str, String);

fn invalid_lineage() -> ExecutionError {
    (
        "pftl_uniswap_cancel_lineage_invalid",
        "missing or inconsistent controller lineage".into(),
    )
}

fn ungoverned() -> ExecutionError {
    (
        "pftl_uniswap_bridge_policy_committee_not_governed",
        "upgraded route requires committed weighted authority".into(),
    )
}

fn invalid_heights() -> ExecutionError {
    (
        "pftl_uniswap_cancel_heights_invalid",
        "expected the signed cancellation height group for this route".into(),
    )
}

fn invalid_export() -> ExecutionError {
    (
        "pftl_uniswap_export_receipt_invalid",
        "no canonical source debit and finalized all-route prefix at the signed height".into(),
    )
}

fn initial_authority<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    rules: &crate::AssetExecutionRules<'_>,
    height: u64,
    controller: &str,
    policy: &EthereumRouteVerificationPolicyV1,
) -> Result<EthereumAuthority<'a>, ExecutionError> {
    let authority = resolve_ethereum_authority(genesis, ledger, policy, rules, height);
    if !rules.bridge_cancel_v2_active_for_genesis(genesis, height) {
        return authority;
    }
    let authority = authority.map_err(|_| ungoverned())?;
    if authority.weighted.is_none() {
        return Err(ungoverned());
    }
    for prior in &ledger.pftl_uniswap_routes {
        if prior.handoff_controller.eq_ignore_ascii_case(controller)
            || prior
                .ethereum_verification_policy
                .as_ref()
                .is_some_and(|old| {
                    old.handoff_controller_code_hash == policy.handoff_controller_code_hash
                })
        {
            let creation = ledger
                .pftl_uniswap_receipts
                .lineage_height(prior)
                .ok_or_else(invalid_lineage)?;
            if !rules.bridge_cancel_v2_active_for_genesis(genesis, creation) {
                return Err(invalid_lineage());
            }
        }
    }
    Ok(authority)
}

pub(crate) fn verify_live_route_initialization_v2(
    genesis: &Genesis,
    ledger: &LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    operation: &PftlUniswapRouteInitV2Operation,
) -> Result<(), ExecutionError> {
    if operation.outbound_verification_class
        != postfiat_types::PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY
        || operation.return_verification_class
            != postfiat_types::PFTL_UNISWAP_TRUST_CLASS_BFT_CHECKPOINT
        || operation.live_value_enabled
    {
        return Err((
            "pftl_uniswap_v2_trust_class_mismatch",
            "v2 route creation requires trustless-finality outbound, BFT-checkpoint return verification, and live value disabled"
                .to_string(),
        ));
    }
    if u64::from(operation.ethereum_verification_policy.minimum_confirmations)
        != operation.return_finality_blocks
    {
        return Err((
            "pftl_uniswap_ethereum_policy_finality_mismatch",
            "v2 return finality blocks must match the governed Ethereum verification policy"
                .to_string(),
        ));
    }
    initial_authority(
        genesis,
        ledger,
        compatibility,
        block_height,
        &operation.handoff_controller,
        &operation.ethereum_verification_policy,
    )
    .map(|_| ())
}

pub(crate) fn verify_live_route_initialization(
    genesis: &Genesis,
    ledger: &LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    operation: &PftlUniswapRouteInitOperation,
) -> Result<(), ExecutionError> {
    if operation.route_trust_class == postfiat_bridge::ROUTE_TRUST_CLASS_CONTROLLED {
        if operation.live_value_enabled {
            return Err((
                "pftl_uniswap_controlled_live_value_forbidden",
                "CONTROLLED routes are rehearsal-only and cannot enable public live-value routing"
                    .to_string(),
            ));
        }
        if operation.ethereum_verification_policy.is_some() {
            return Err((
                "pftl_uniswap_controlled_policy_forbidden",
                "CONTROLLED routes must not claim a checkpoint-verification policy".to_string(),
            ));
        }
        return Ok(());
    }
    if operation.route_trust_class != postfiat_bridge::ROUTE_TRUST_CLASS_BFT_CHECKPOINT {
        return Err((
            "pftl_uniswap_ethereum_trust_class_mismatch",
            "strict routes must declare CONTROLLED rehearsal or BFT_CHECKPOINT trust class"
                .to_string(),
        ));
    }
    let policy = operation
        .ethereum_verification_policy
        .as_ref()
        .ok_or_else(missing_external_verification)?;
    if u64::from(policy.minimum_confirmations) != operation.return_finality_blocks {
        return Err((
            "pftl_uniswap_ethereum_policy_finality_mismatch",
            "route finality blocks must exactly match the governed Ethereum verification policy"
                .to_string(),
        ));
    }
    let committee = initial_authority(
        genesis,
        ledger,
        compatibility,
        block_height,
        &operation.handoff_controller,
        policy,
    )?;
    committee.source.validate().map_err(|error| {
        (
            "bad_pftl_uniswap_ethereum_committee",
            format!("Ethereum checkpoint committee is invalid: {error:?}"),
        )
    })
}

pub(crate) fn verify_live_route_reference<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    route: &PftlUniswapConsensusRouteState,
) -> Result<Option<EthereumAuthority<'a>>, ExecutionError> {
    if route.route_trust_class == postfiat_bridge::ROUTE_TRUST_CLASS_CONTROLLED {
        if route.live_value_enabled || route.ethereum_verification_policy.is_some() {
            return Err((
                "pftl_uniswap_controlled_route_policy_mismatch",
                "CONTROLLED route state must disable public live value and omit checkpoint policy"
                    .to_string(),
            ));
        }
        return Ok(None);
    }
    if route.route_trust_class != postfiat_bridge::ROUTE_TRUST_CLASS_BFT_CHECKPOINT {
        return Err((
            "pftl_uniswap_ethereum_trust_class_mismatch",
            "strict route state is neither CONTROLLED rehearsal nor BFT_CHECKPOINT".to_string(),
        ));
    }
    let policy = route
        .ethereum_verification_policy
        .as_ref()
        .ok_or_else(missing_external_verification)?;
    if u64::from(policy.minimum_confirmations) != route.return_finality_blocks {
        return Err((
            "pftl_uniswap_ethereum_policy_finality_mismatch",
            "route finality blocks do not match the governed Ethereum verification policy"
                .to_string(),
        ));
    }
    resolve_ethereum_authority(genesis, ledger, policy, compatibility, block_height).map(Some)
}

pub(crate) fn verify_live_export(
    genesis: &Genesis,
    ledger: &LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    route: &PftlUniswapConsensusRouteState,
    operation: &postfiat_types::PftlUniswapExportDebitOperation,
) -> Result<(), ExecutionError> {
    let authority =
        verify_live_route_reference(genesis, ledger, compatibility, block_height, route)?;
    if compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height) {
        if let Some(authority) = authority {
            let creation = ledger
                .pftl_uniswap_receipts
                .lineage_height(route)
                .filter(|h| *h <= block_height)
                .ok_or_else(invalid_lineage)?;
            if compatibility.bridge_cancel_v2_active_for_genesis(genesis, creation) {
                if authority.weighted.is_none() {
                    return Err(ungoverned());
                }
                if operation.settlement_value_atoms.unwrap_or(0) == 0 {
                    return Err((
                        "pftl_uniswap_cancel_settlement_missing",
                        "upgraded exports must lock positive settlement value".into(),
                    ));
                }
            } else if route.v2.is_none() {
                return Err((
                    "pftl_uniswap_legacy_handoff_export_disabled",
                    "full-tuple handoff only permits exits".into(),
                ));
            }
        } else {
            return Ok(());
        }
    }
    operation
        .ethereum_packet_digest
        .as_ref()
        .ok_or_else(missing_external_verification)?;
    let expected_schema = if let Some(v2) = &route.v2 {
        if v2.outbound_verification_class
            != postfiat_types::PFTL_UNISWAP_TRUST_CLASS_TRUSTLESS_FINALITY
        {
            return Err((
                "pftl_uniswap_outbound_trust_class_mismatch",
                "v2 live export requires TRUSTLESS_FINALITY outbound verification".to_string(),
            ));
        }
        postfiat_types::PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V2
    } else {
        postfiat_types::PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V1
    };
    if operation.ethereum_packet_schema_version != Some(expected_schema) {
        return Err((
            "pftl_uniswap_ethereum_packet_schema_mismatch",
            "live export requires the exact supported Ethereum packet schema version".to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn verify_destination_consume(
    genesis: &Genesis,
    ledger: &LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    route: &PftlUniswapConsensusRouteState,
    packet: &PftlUniswapConsensusExportPacket,
    operation: &PftlUniswapDestinationConsumeOperation,
) -> Result<(), ExecutionError> {
    crate::ethereum_beacon::require_inbound(
        genesis,
        block_height,
        operation.external_event_proof.as_ref(),
    )?;
    if genesis.inbound_required(block_height)
        && route.route_trust_class == postfiat_bridge::ROUTE_TRUST_CLASS_CONTROLLED
    {
        return Err(missing_external_verification());
    }
    let Some(authority) =
        verify_live_route_reference(genesis, ledger, compatibility, block_height, route)?
    else {
        // Operator authorization, finality-depth arithmetic, packet status,
        // replay protection, and supply movement remain consensus enforced.
        return Ok(());
    };
    let (checkpoint, log) = verified_external_log(
        genesis,
        &authority,
        route,
        operation.external_event_proof.as_ref(),
    )?;
    require_operation_heights(
        checkpoint.block_number,
        checkpoint.observed_head_number,
        operation.consumed_height,
        operation.finalized_height,
    )?;
    let controller = evm_address("handoff controller", &route.handoff_controller)?;
    let source_packet_hash = hex_exact::<48>("source packet hash", &operation.packet_hash)?;
    let legacy_source_packet_commitment = ethereum_keccak256(&source_packet_hash);
    let v2_source_packet_commitment = solidity_abi_two_dynamic_keccak(
        b"postfiat.pftl_uniswap.source_packet.v1",
        &source_packet_hash,
    );
    let recipient = evm_address("packet recipient", &packet.ethereum_recipient)?;
    let route_config_commitment = ethereum_keccak256(&hex_exact::<48>(
        "route config digest",
        &route.route_config_digest,
    )?);
    let route_trust_class = ethereum_keccak256(route.route_trust_class.as_bytes());
    let packet_digest = packet
        .ethereum_packet_digest
        .as_ref()
        .ok_or_else(missing_external_verification)
        .and_then(|digest| hex_exact::<32>("Ethereum packet digest", digest))?;
    require_packet_schema(route, packet)?;
    let event_matches = match decode_packet_consumed_event(&log, controller) {
        Ok(event) => {
            event.packet_digest == packet_digest
                && event.source_packet_commitment == legacy_source_packet_commitment
                && event.recipient == recipient
                && event.route_config_commitment == route_config_commitment
                && event.route_trust_class == route_trust_class
                && event.mint_amount_atoms == packet.amount_atoms
                && event.settlement_amount_atoms != 0
        }
        Err(_) => {
            let event =
                decode_packet_consumed_event_v2(&log, controller).map_err(external_proof_error)?;
            event.packet_digest == packet_digest
                && event.source_packet_commitment == v2_source_packet_commitment
                && event.recipient == recipient
                && event.mint_amount_atoms == packet.amount_atoms
        }
    };
    if !event_matches {
        return Err((
            "pftl_uniswap_ethereum_event_binding_mismatch",
            "PacketConsumed does not exactly bind the source packet, governed route, recipient, trust class, and amount"
                .to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn verify_source_refund(
    genesis: &Genesis,
    ledger: &LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    route: &PftlUniswapConsensusRouteState,
    packet: &PftlUniswapConsensusExportPacket,
    operation: &PftlUniswapRefundSourceOperation,
) -> Result<(), ExecutionError> {
    let hardened = compatibility.bridge_cancel_v2_active_for_genesis(genesis, block_height);
    let heights = operation
        .cancellation_heights()
        .map_err(|_| invalid_heights())?;
    let verified = route.route_trust_class != postfiat_bridge::ROUTE_TRUST_CLASS_CONTROLLED;
    if heights.is_some() != (hardened && verified) {
        return Err(invalid_heights());
    }
    if hardened {
        if route.route_id != operation.route_id
            || operation.packet_hash != packet.packet_hash
            || route.export_packets.get(&operation.packet_hash) != Some(packet)
        {
            return Err(invalid_lineage());
        }
        if route.outstanding_bridge_claims_atoms < packet.amount_atoms {
            return Err((
                "pftl_uniswap_claim_underflow",
                "insufficient bridge claims".into(),
            ));
        }
        if route
            .pftl_spendable_supply_atoms
            .checked_add(packet.amount_atoms)
            .is_none()
        {
            return Err((
                "pftl_uniswap_supply_overflow",
                "native supply overflow".into(),
            ));
        }
        if verified {
            require_packet_schema(route, packet)?;
            packet
                .ethereum_packet_digest
                .as_ref()
                .ok_or_else(missing_external_verification)?;
        }
        route
            .validate()
            .map_err(|e| ("bad_pftl_uniswap_route", e))?;
    }
    crate::ethereum_beacon::require_inbound(
        genesis,
        block_height,
        operation.external_event_proof.as_ref(),
    )?;
    if genesis.inbound_required(block_height)
        && route.route_trust_class == postfiat_bridge::ROUTE_TRUST_CLASS_CONTROLLED
    {
        return Err(missing_external_verification());
    }
    let Some(authority) =
        verify_live_route_reference(genesis, ledger, compatibility, block_height, route)?
    else {
        // Controlled rehearsals never claim external evidence.
        return Ok(());
    };
    let (checkpoint, log) = verified_external_log(
        genesis,
        &authority,
        route,
        operation.external_event_proof.as_ref(),
    )?;
    if let Some((cancelled, finalized, tree)) = heights {
        require_operation_heights(
            checkpoint.block_number,
            checkpoint.observed_head_number,
            cancelled,
            finalized,
        )?;
        if cancelled
            .checked_add(route.return_finality_blocks)
            .is_none_or(|n| n > finalized)
        {
            return Err((
                "invalid_pftl_uniswap_ethereum_checkpoint",
                "insufficient cancellation finality".into(),
            ));
        }
        if tree < packet.source_height || tree >= block_height {
            return Err(invalid_export());
        }
        let history = &ledger.pftl_uniswap_receipts;
        if !history.has_parent_coverage(block_height) {
            return Err(invalid_export());
        }
        let debit = history
            .debit_hash(&route.route_id, packet)
            .ok_or_else(invalid_export)?;
        let root = history.root_at(tree).ok_or_else(invalid_export)?;
        let creation = history
            .lineage_height(route)
            .filter(|h| *h <= packet.source_height)
            .ok_or_else(invalid_lineage)?;
        let upgraded = compatibility.bridge_cancel_v2_active_for_genesis(genesis, creation);
        if upgraded && authority.weighted.is_none() {
            return Err(ungoverned());
        }
        let receipt = postfiat_bridge::source_receipt_commitment(&root, &debit);
        return verify_cancellation_log(
            route,
            packet,
            &log,
            receipt,
            checkpoint.block_number,
            upgraded,
        );
    }
    // Archived V1 blocks deliberately retain their original binding checks.
    let controller = evm_address("handoff controller", &route.handoff_controller)?;
    let event = decode_packet_cancelled_event(&log, controller).map_err(external_proof_error)?;
    require_packet_schema(route, packet)?;
    let source_packet_hash = hex_exact::<48>("source packet hash", &operation.packet_hash)?;
    let source_packet_commitment =
        source_packet_commitment(route.v2.is_some(), &source_packet_hash);
    let packet_digest = packet
        .ethereum_packet_digest
        .as_ref()
        .ok_or_else(missing_external_verification)
        .and_then(|digest| hex_exact::<32>("Ethereum packet digest", digest))?;
    if event.packet_digest != packet_digest
        || event.source_packet_commitment != source_packet_commitment
        || event.deadline != packet.destination_deadline_seconds
        || event.cancelled_at <= event.deadline
    {
        return Err((
            "pftl_uniswap_ethereum_cancellation_binding_mismatch",
            "PacketCancelled does not exactly bind the source packet and expired destination deadline"
                .to_string(),
        ));
    }
    Ok(())
}

pub(crate) fn verify_cancellation_log(
    route: &PftlUniswapConsensusRouteState,
    packet: &PftlUniswapConsensusExportPacket,
    log: &postfiat_bridge::EthereumLogV1,
    receipt: [u8; 32],
    block: u64,
    upgraded: bool,
) -> Result<(), ExecutionError> {
    let controller = evm_address("handoff controller", &route.handoff_controller)?;
    let opposite = if upgraded {
        postfiat_bridge::packet_cancelled_v1_topic()
    } else {
        postfiat_bridge::packet_cancelled_v2_topic()
    };
    if log.emitter == controller && log.topics.len() == 4 && log.topics[0] == opposite {
        return Err((
            "pftl_uniswap_cancel_version_mismatch",
            "cancellation event contradicts controller lineage".into(),
        ));
    }
    let packet_digest = hex_exact::<32>(
        "Ethereum packet digest",
        packet
            .ethereum_packet_digest
            .as_deref()
            .ok_or_else(missing_external_verification)?,
    )?;
    let source = source_packet_commitment(
        route.v2.is_some(),
        &hex_exact::<48>("source packet hash", &packet.packet_hash)?,
    );
    let matches = if upgraded {
        let e = postfiat_bridge::decode_packet_cancelled_event_v2(log, controller)
            .map_err(external_proof_error)?;
        if e.cancelled_block_height != block {
            return Err((
                "pftl_uniswap_ethereum_height_mismatch",
                "cancellation log height differs from certificate".into(),
            ));
        }
        e.packet_digest == packet_digest
            && e.source_packet_commitment == source
            && e.source_receipt_commitment == receipt
            && e.deadline == packet.destination_deadline_seconds
            && e.cancelled_at > e.deadline
            && e.route_id_commitment == ethereum_keccak256(route.route_id.as_bytes())
            && e.sender_commitment == ethereum_keccak256(packet.source_wallet.as_bytes())
            && e.ethereum_recipient == evm_address("recipient", &packet.ethereum_recipient)?
            && e.asset_commitment
                == ethereum_keccak256(&hex_exact::<48>(
                    "native asset",
                    &route.native_nav_asset_id,
                )?)
            && e.settlement_asset_commitment
                == ethereum_keccak256(&hex_exact::<48>(
                    "settlement asset",
                    &route.settlement_asset_id,
                )?)
            && e.refund_amount_atoms == packet.amount_atoms
            && e.settlement_value_atoms > 0
            && Some(e.settlement_value_atoms) == packet.settlement_value_atoms
    } else {
        let e = decode_packet_cancelled_event(log, controller).map_err(external_proof_error)?;
        e.packet_digest == packet_digest
            && e.source_packet_commitment == source
            && e.source_receipt_commitment == receipt
            && e.deadline == packet.destination_deadline_seconds
            && e.cancelled_at > e.deadline
    };
    if !matches {
        return Err((
            "pftl_uniswap_ethereum_cancellation_binding_mismatch",
            "cancellation differs from the locked debit, route, receipt or deadline".into(),
        ));
    }
    Ok(())
}

pub(crate) fn verify_return_import(
    genesis: &Genesis,
    ledger: &LedgerState,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
    route: &PftlUniswapConsensusRouteState,
    operation: &PftlUniswapReturnImportOperation,
) -> Result<(), ExecutionError> {
    crate::ethereum_beacon::require_inbound(
        genesis,
        block_height,
        operation.external_event_proof.as_ref(),
    )?;
    if genesis.inbound_required(block_height)
        && route.route_trust_class == postfiat_bridge::ROUTE_TRUST_CLASS_CONTROLLED
    {
        return Err(missing_external_verification());
    }
    let Some(authority) =
        verify_live_route_reference(genesis, ledger, compatibility, block_height, route)?
    else {
        // Controlled return imports are issuer/reserve-operator attested.
        return Ok(());
    };
    let (checkpoint, log) = verified_external_log(
        genesis,
        &authority,
        route,
        operation.external_event_proof.as_ref(),
    )?;
    require_operation_heights(
        checkpoint.block_number,
        checkpoint.observed_head_number,
        operation.burn_height,
        operation.finalized_height,
    )?;
    let controller = evm_address("handoff controller", &route.handoff_controller)?;
    let expected_return_id = hex_exact::<32>("return burn id", &operation.burn_event_hash)?;
    let expected_sender = evm_address("Ethereum sender", &operation.ethereum_sender)?;
    let expected_nonce = hex_exact::<32>("return nonce", &operation.return_nonce)?;
    let expected_asset = hex_exact::<48>("native NAV asset", &operation.native_nav_asset_id)?;
    let expected_wrapped = evm_address("wrapped NAVCoin", &operation.wrapped_navcoin_token)?;
    let event_matches = match decode_return_burned_event(&log, controller) {
        Ok(event) => {
            event.return_burn_id == expected_return_id
                && event.ethereum_sender == expected_sender
                && event.return_nonce == expected_nonce
                && event.pftl_recipient == operation.pftl_recipient
                && event.native_nav_asset_id == expected_asset
                && event.amount_atoms == operation.amount_atoms
                && event.ethereum_chain_id == operation.ethereum_chain_id
                && event.bridge_controller == controller
                && event.wrapped_navcoin == expected_wrapped
                && event.burn_height == operation.burn_height
        }
        Err(_) => {
            let event =
                decode_return_burned_event_v2(&log, controller).map_err(external_proof_error)?;
            event.return_burn_id == expected_return_id
                && event.ethereum_sender == expected_sender
                && event.return_nonce == expected_nonce
                && event.pftl_recipient == operation.pftl_recipient
                && event.amount_atoms == operation.amount_atoms
        }
    };
    if !event_matches {
        return Err((
            "pftl_uniswap_ethereum_return_binding_mismatch",
            "ReturnBurned does not exactly bind every governed return-import field".to_string(),
        ));
    }
    Ok(())
}

/// Expected fields come from route and packet state, never from the proof.
pub enum ExpectedNavcoinEvent<'a> {
    Consumption(&'a postfiat_bridge::PacketConsumedEventV2),
    Cancellation(&'a postfiat_bridge::PacketCancelledEventV2),
    Return(&'a postfiat_bridge::ReturnBurnedEventV2),
}

/// Verify V2 evidence against a retained Ethereum header. This does not
/// authorize a balance change, mark the packet spent or accept a certificate.
pub fn verify_beacon_navcoin_event(
    registry: &crate::ethereum_beacon::BeaconHeaderRegistry,
    block_number: u64,
    proof: &postfiat_bridge::EthereumReceiptProofV1,
    log_index: usize,
    expected: ExpectedNavcoinEvent<'_>,
) -> Result<(), ExecutionError> {
    let header = registry.get_header(block_number).ok_or((
        "unknown_ethereum_finalized_header",
        "requested Ethereum block is not retained".into(),
    ))?;
    let log = header
        .verify_receipt_log(proof, log_index)
        .map_err(external_proof_error)?;
    let matches = match expected {
        ExpectedNavcoinEvent::Consumption(event) => {
            decode_packet_consumed_event_v2(&log, event.controller).map_err(external_proof_error)?
                == *event
        }
        ExpectedNavcoinEvent::Cancellation(event) => {
            event.cancelled_block_height == block_number
                && postfiat_bridge::decode_packet_cancelled_event_v2(&log, event.controller)
                    .map_err(external_proof_error)?
                    == *event
        }
        ExpectedNavcoinEvent::Return(event) => {
            decode_return_burned_event_v2(&log, event.controller).map_err(external_proof_error)?
                == *event
        }
    };
    if !matches {
        return Err((
            "pftl_uniswap_ethereum_event_binding_mismatch",
            "finalized Ethereum log differs from expected NAVCoin event".into(),
        ));
    }
    Ok(())
}

fn verified_external_log(
    genesis: &Genesis,
    committee: &EthereumAuthority<'_>,
    route: &PftlUniswapConsensusRouteState,
    proof: Option<&EthereumExternalEventProofV1>,
) -> Result<
    (
        postfiat_types::EthereumFinalizedCheckpointV1,
        postfiat_bridge::EthereumLogV1,
    ),
    ExecutionError,
> {
    let policy = route
        .ethereum_verification_policy
        .as_ref()
        .ok_or_else(missing_external_verification)?;
    let proof = proof.ok_or_else(missing_external_verification)?;
    let (checkpoint, _) = committee
        .verify(&proof.checkpoint_certificate)
        .map_err(|error| {
            (
                "invalid_pftl_uniswap_ethereum_checkpoint",
                format!("Ethereum checkpoint certificate is invalid: {error:?}"),
            )
        })?;
    bind_checkpoint_to_route(genesis, route, policy, checkpoint)?;
    let log_index = usize::try_from(proof.log_index).map_err(|_| {
        (
            "invalid_pftl_uniswap_ethereum_log_index",
            "Ethereum log index exceeds this platform's addressable range".to_string(),
        )
    })?;
    let log =
        verify_ethereum_receipt_log(checkpoint.receipts_root, &proof.receipt_proof, log_index)
            .map_err(external_proof_error)?;
    Ok((checkpoint.clone(), log))
}

/// The source remains the FastLane roster for rotation and prepare-fence checks.
/// Weights can only come from the dated governance projection.
pub struct EthereumAuthority<'a> {
    pub source: &'a FastSwapCommitteeV1,
    pub weighted: Option<postfiat_bridge::BridgeAttestationCommittee<'a>>,
}

impl EthereumAuthority<'_> {
    pub fn verify<'c>(
        &self,
        certificate: &'c postfiat_types::EthereumCheckpointCertificateV1,
    ) -> Result<
        (
            &'c postfiat_types::EthereumFinalizedCheckpointV1,
            FastSwapOpaqueHashV1,
        ),
        postfiat_bridge::EthereumCheckpointVerificationError,
    > {
        match &self.weighted {
            Some(c) => postfiat_bridge::verify_weighted_ethereum_checkpoint_certificate(
                c,
                &self.source.domain.chain,
                self.source.domain.committee_epoch,
                certificate,
            ),
            None => verify_ethereum_checkpoint_certificate(self.source, certificate),
        }
    }
}

fn invalid_binding() -> ExecutionError {
    (
        postfiat_types::INVALID_BRIDGE_QUORUM_V2_BINDING,
        "expected a unique governed weighted bridge committee".into(),
    )
}

pub fn weighted_bridge_authority<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    binding: &postfiat_types::BridgeQuorumBinding,
) -> Result<EthereumAuthority<'a>, ExecutionError> {
    let profile = genesis.validator_profile.is_some();
    if profile != genesis.root_account_hash.is_some() {
        return Err(invalid_binding());
    }
    let mut sources = ledger.fastswap_committees.iter().filter(|c| {
        c.domain.committee_epoch == binding.epoch && c.domain.committee_root == binding.source_root
    });
    let source = sources.next().ok_or_else(invalid_binding)?;
    if sources.next().is_some()
        || !source.domain.matches_validator_profile(profile)
        || source.domain.chain.chain_id != genesis.chain_id
        || source.domain.chain.protocol_version != genesis.protocol_version
        || source.domain.chain.genesis_hash.0
            != hex_exact::<48>("genesis hash", &crate::genesis_hash(genesis))?
    {
        return Err(invalid_binding());
    }
    let weighted =
        postfiat_bridge::BridgeAttestationCommittee::weighted_ethereum(source, &binding.weights)
            .map_err(|_| invalid_binding())?;
    postfiat_bridge::validate_bridge_committee(&weighted).map_err(|_| invalid_binding())?;
    Ok(EthereumAuthority {
        source,
        weighted: Some(weighted),
    })
}

pub fn resolve_ethereum_authority<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    policy: &EthereumRouteVerificationPolicyV1,
    compatibility: &crate::AssetExecutionRules<'_>,
    block_height: u64,
) -> Result<EthereumAuthority<'a>, ExecutionError> {
    if let Some(source) = find_v1_committee(genesis, ledger, policy)? {
        return Ok(EthereumAuthority {
            source,
            weighted: None,
        });
    }
    if !compatibility.bridge_quorum_policy_v2_active_for_genesis(genesis, block_height) {
        return Err(missing_committee());
    }
    let gate = genesis
        .bridge_quorum_policy_v2_activation_height
        .or(compatibility.bridge_quorum_policy_v2_activation_height)
        .ok_or_else(invalid_binding)?;
    let bindings = compatibility
        .bridge_governance
        .ok_or_else(invalid_binding)?
        .bridge_quorum_bindings()
        .filter(|(binding, record)| {
            binding.epoch == policy.authority_epoch
                && record.activated_height >= gate
                && record.activated_height < block_height
        });
    let mut matched = None;
    let mut rosters = std::collections::BTreeSet::new();
    for (binding, record) in bindings {
        if !rosters.insert(binding.source_root) {
            return Err(invalid_binding());
        }
        let authority = weighted_bridge_authority(genesis, ledger, &binding)?;
        if authority.weighted.as_ref().map(|c| c.committee_root) != Some(policy.committee_root) {
            continue;
        }
        if matched.is_some()
            || record.chain_id != genesis.chain_id
            || record.protocol_version != genesis.protocol_version
            || record.genesis_hash != crate::genesis_hash(genesis)
        {
            return Err(invalid_binding());
        }
        matched = Some(authority);
    }
    matched.ok_or_else(invalid_binding)
}

pub(crate) fn committee_for_policy<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    policy: &EthereumRouteVerificationPolicyV1,
) -> Result<&'a FastSwapCommitteeV1, ExecutionError> {
    find_v1_committee(genesis, ledger, policy)?.ok_or_else(missing_committee)
}

fn missing_committee() -> ExecutionError {
    (
        "missing_pftl_uniswap_ethereum_committee",
        "no governed committee exactly matches the route's Ethereum verification authority".into(),
    )
}

fn find_v1_committee<'a>(
    genesis: &Genesis,
    ledger: &'a LedgerState,
    policy: &EthereumRouteVerificationPolicyV1,
) -> Result<Option<&'a FastSwapCommitteeV1>, ExecutionError> {
    policy.validate().map_err(|error| {
        (
            "bad_pftl_uniswap_ethereum_policy",
            format!("Ethereum route verification policy is invalid: {error:?}"),
        )
    })?;
    let expected_genesis = hex_exact::<48>("genesis hash", &crate::genesis_hash(genesis))?;
    Ok(ledger.fastswap_committees.iter().find(|committee| {
        committee.domain.committee_epoch == policy.authority_epoch
            && committee.domain.committee_root == policy.committee_root
            && committee.domain.chain.chain_id == genesis.chain_id
            && committee.domain.chain.genesis_hash == FastSwapOpaqueHashV1(expected_genesis)
            && committee.domain.chain.protocol_version == genesis.protocol_version
            && committee
                .domain
                .matches_validator_profile(genesis.root_account_hash.is_some())
    }))
}

fn bind_checkpoint_to_route(
    genesis: &Genesis,
    route: &PftlUniswapConsensusRouteState,
    policy: &EthereumRouteVerificationPolicyV1,
    checkpoint: &postfiat_types::EthereumFinalizedCheckpointV1,
) -> Result<(), ExecutionError> {
    let route_digest = FastSwapOpaqueHashV1(hex_exact::<48>(
        "route config digest",
        &route.route_config_digest,
    )?);
    let controller = evm_address("handoff controller", &route.handoff_controller)?;
    let wrapped = evm_address("wrapped NAVCoin", &route.wrapped_navcoin_token)?;
    if checkpoint.pftl_domain.chain_id != genesis.chain_id
        || checkpoint.pftl_domain.genesis_hash
            != FastSwapOpaqueHashV1(hex_exact::<48>(
                "genesis hash",
                &crate::genesis_hash(genesis),
            )?)
        || checkpoint.pftl_domain.protocol_version != genesis.protocol_version
        || checkpoint.route_id != route.route_id
        || checkpoint.route_config_digest != route_digest
        || checkpoint.ethereum_chain_id != route.ethereum_chain_id
        || checkpoint.minimum_confirmations != policy.minimum_confirmations
        || checkpoint.authority_epoch != policy.authority_epoch
        || checkpoint.committee_root != policy.committee_root
        || checkpoint.handoff_controller != controller
        || checkpoint.wrapped_navcoin_token != wrapped
        || checkpoint.handoff_controller_code_hash != policy.handoff_controller_code_hash
        || checkpoint.wrapped_navcoin_code_hash != policy.wrapped_navcoin_code_hash
    {
        return Err((
            "pftl_uniswap_ethereum_checkpoint_route_mismatch",
            "Ethereum checkpoint does not exactly match the chain, route, authority, contracts, and governed code hashes"
                .to_string(),
        ));
    }
    Ok(())
}

fn require_operation_heights(
    checkpoint_block: u64,
    checkpoint_head: u64,
    operation_block: u64,
    operation_head: u64,
) -> Result<(), ExecutionError> {
    if checkpoint_block != operation_block || checkpoint_head != operation_head {
        return Err((
            "pftl_uniswap_ethereum_height_mismatch",
            "operation block/finality heights do not match the certified Ethereum checkpoint"
                .to_string(),
        ));
    }
    Ok(())
}

fn evm_address(field: &'static str, value: &str) -> Result<[u8; 20], ExecutionError> {
    let hex = value.strip_prefix("0x").ok_or_else(|| {
        (
            "bad_pftl_uniswap_ethereum_address",
            format!("{field} is not 0x-prefixed"),
        )
    })?;
    hex_exact(field, hex)
}

fn hex_exact<const N: usize>(field: &'static str, value: &str) -> Result<[u8; N], ExecutionError> {
    let bytes = hex_to_bytes(value).map_err(|_| {
        (
            "bad_pftl_uniswap_ethereum_hex",
            format!("{field} is not canonical hexadecimal"),
        )
    })?;
    bytes.try_into().map_err(|bytes: Vec<u8>| {
        (
            "bad_pftl_uniswap_ethereum_hex_length",
            format!("{field} has {} bytes; expected {N}", bytes.len()),
        )
    })
}

fn missing_external_verification() -> ExecutionError {
    (
        "pftl_uniswap_external_verification_required",
        "live PFTL-Uniswap transitions require a governed Ethereum checkpoint and receipt proof"
            .to_string(),
    )
}

fn require_packet_schema(
    route: &PftlUniswapConsensusRouteState,
    packet: &PftlUniswapConsensusExportPacket,
) -> Result<(), ExecutionError> {
    let expected_schema = expected_packet_schema(route.v2.is_some());
    if packet.ethereum_packet_schema_version != Some(expected_schema) {
        return Err((
            "pftl_uniswap_ethereum_packet_schema_mismatch",
            "external evidence packet schema does not match the governed route generation"
                .to_string(),
        ));
    }
    Ok(())
}

fn expected_packet_schema(route_is_v2: bool) -> u32 {
    if route_is_v2 {
        postfiat_types::PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V2
    } else {
        postfiat_types::PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V1
    }
}

fn source_packet_commitment(route_is_v2: bool, source_packet_hash: &[u8]) -> [u8; 32] {
    if route_is_v2 {
        solidity_abi_two_dynamic_keccak(
            b"postfiat.pftl_uniswap.source_packet.v1",
            source_packet_hash,
        )
    } else {
        ethereum_keccak256(source_packet_hash)
    }
}

fn solidity_abi_two_dynamic_keccak(first: &[u8], second: &[u8]) -> [u8; 32] {
    fn push_word(output: &mut Vec<u8>, value: usize) {
        let mut word = [0_u8; 32];
        word[24..].copy_from_slice(&(value as u64).to_be_bytes());
        output.extend_from_slice(&word);
    }

    fn padded_len(value: &[u8]) -> usize {
        value.len().div_ceil(32) * 32
    }

    fn push_dynamic(output: &mut Vec<u8>, value: &[u8]) {
        push_word(output, value.len());
        output.extend_from_slice(value);
        output.resize(output.len() + (padded_len(value) - value.len()), 0);
    }

    let first_offset = 64;
    let second_offset = first_offset + 32 + padded_len(first);
    let mut encoded = Vec::with_capacity(second_offset + 32 + padded_len(second));
    push_word(&mut encoded, first_offset);
    push_word(&mut encoded, second_offset);
    push_dynamic(&mut encoded, first);
    push_dynamic(&mut encoded, second);
    ethereum_keccak256(&encoded)
}

fn external_proof_error(error: postfiat_bridge::EthereumProofError) -> ExecutionError {
    (
        "invalid_pftl_uniswap_ethereum_receipt_proof",
        format!("{}: {error}", error.code()),
    )
}

#[cfg(test)]
mod tests {
    use super::{expected_packet_schema, source_packet_commitment};

    #[test]
    fn packet_schema_tracks_route_generation() {
        assert_eq!(
            expected_packet_schema(false),
            postfiat_types::PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V1
        );
        assert_eq!(
            expected_packet_schema(true),
            postfiat_types::PFTL_UNISWAP_EXTERNAL_PACKET_SCHEMA_V2
        );
    }

    #[test]
    fn v2_source_packet_commitment_matches_mainnet_event() {
        let packet_hash = postfiat_crypto_provider::hex_to_bytes(
            "2c2703aba07fc4a33d51b0c97daed6274b517d1de2b8e05c7d39132b93793f0cd838f0194ad91b6a7cbaa4e37b0b5909",
        )
        .expect("packet hash");
        let expected = postfiat_crypto_provider::hex_to_bytes(
            "7881b25a6c18bd04d6984334c99bbb7a9ff56713fedd0939df0855686ff8e74a",
        )
        .expect("event commitment");
        assert_eq!(
            source_packet_commitment(true, &packet_hash),
            expected.as_slice()
        );
        assert_eq!(
            source_packet_commitment(false, &packet_hash),
            postfiat_bridge::ethereum_keccak256(&packet_hash)
        );
    }
}
