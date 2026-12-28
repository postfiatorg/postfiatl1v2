use super::{
    ethereum_keccak256, hex_to_bytes, validate_pftl_uniswap_packet_against_config, BridgeError,
    PftlUniswapMintAndSwapPacket, PftlUniswapRouteConfig,
};

fn word(n: u64) -> [u8; 32] {
    let mut out = [0; 32];
    out[24..].copy_from_slice(&n.to_be_bytes());
    out
}

fn fixed(value: &str, size: usize) -> Result<[u8; 32], BridgeError> {
    let bytes = hex_to_bytes(value.strip_prefix("0x").unwrap_or(value))
        .ok()
        .filter(|v| v.len() == size)
        .ok_or_else(|| BridgeError::new("bad_handoff_word", "expected an address or bytes32"))?;
    let mut out = [0; 32];
    out[32 - size..].copy_from_slice(&bytes);
    Ok(out)
}

fn dynamic(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend(word(bytes.len() as u64));
    out.extend_from_slice(bytes);
    out.resize(out.len().next_multiple_of(32), 0);
}

/// Only for a newly pinned handoff deployment. The historical JSON packet ID
/// and schema are independent of the controller's Solidity debit digest.
pub fn pftl_uniswap_handoff_digest_v2(
    packet: &PftlUniswapMintAndSwapPacket,
    config: &PftlUniswapRouteConfig,
    destination_chain_id: u64,
    deployed_route_id_commitment: [u8; 32],
) -> Result<[u8; 32], BridgeError> {
    validate_pftl_uniswap_packet_against_config(packet, config)?;
    if destination_chain_id == 0
        || deployed_route_id_commitment != ethereum_keccak256(config.route_id.as_bytes())
    {
        return Err(BridgeError::new(
            "route_packet_config_mismatch",
            "wrong deployed handoff route",
        ));
    }
    let mut encoded = Vec::new();
    encoded.extend(word(64));
    encoded.extend(word(160));
    dynamic(
        &mut encoded,
        b"postfiat.pftl_uniswap.mint_and_swap_packet.v2",
    );
    // Offsets in the 21-field dynamic tuple are relative to its own head.
    let mut tuple = vec![0; 21 * 32];
    for (i, field) in [
        (0, packet.config_digest.as_str()),
        (1, &packet.source_packet_hash),
        (2, ""),
        (3, ""),
        (8, &packet.settlement_asset_id),
        (9, &packet.native_nav_asset_id),
        (10, &packet.pricing_reserve_packet_hash),
    ] {
        let offset = word(tuple.len() as u64);
        tuple[i * 32..(i + 1) * 32].copy_from_slice(&offset);
        let bytes = hex_to_bytes(field)
            .map_err(|_| BridgeError::new("bad_handoff_bytes", "invalid tuple bytes"))?;
        dynamic(&mut tuple, &bytes);
    }
    for (i, value) in [
        (4, word(destination_chain_id)),
        (5, fixed(&config.handoff_controller, 20)?),
        (6, fixed(&packet.wrapped_navcoin_token, 20)?),
        (7, ethereum_keccak256(packet.source_wallet.as_bytes())),
        (11, fixed(&packet.uniswap_pool_id_or_path, 32)?),
        (12, fixed(&packet.swap_path_hash, 32)?),
        (13, fixed(&packet.ethereum_recipient, 20)?),
        (14, fixed(&packet.token_out, 20)?),
        (15, word(packet.settlement_amount_atoms)),
        (16, word(packet.mint_amount_atoms)),
        (17, word(packet.minimum_output_atoms)),
        (18, word(packet.pricing_nav_epoch)),
        (19, word(packet.deadline_seconds)),
        (20, fixed(&packet.nonce, 32)?),
    ] {
        tuple[i * 32..(i + 1) * 32].copy_from_slice(&value);
    }
    encoded.extend(tuple);
    Ok(ethereum_keccak256(&encoded))
}
