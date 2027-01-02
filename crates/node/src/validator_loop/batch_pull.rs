//! Only the signed payload and proposal retained by a prepare voter can
//! answer a pull. No peer-selected filename, directory scan or block import.
use super::*;

const REPLY: &str = "validator_loop_batch_reply";
const PULL_MS: u64 = 3000;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Retained {
    pub(super) proposal: BlockProposalFile,
    pub(super) batch: String,
}

fn location(dir: &Path, height: u64, hash: &str) -> Result<PathBuf, String> {
    if hash.len() != 96 || !hash.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err("invalid pull commitment".into());
    }
    Ok(validator_loop_dir(dir)
        .join("rounds")
        .join(format!("h{height}-retained-{hash}"))
        .join("prepared.json"))
}

// Block construction hashes the compact serialization of the typed batch.
// The sender may have submitted pretty JSON with different whitespace.
fn canonical<T: serde::de::DeserializeOwned + serde::Serialize>(
    batch: &str,
) -> Result<String, String> {
    serde_json::from_str::<T>(batch)
        .and_then(|b| serde_json::to_string(&b))
        .map_err(|e| e.to_string())
}

pub(super) fn check(dir: &Path, height: u64, hash: &str, item: &Retained) -> Result<(), String> {
    let block = &item.proposal;
    let canonical_batch = match block.batch_kind.as_str() {
        "transparent" => canonical::<postfiat_types::TransactionBatch>(&item.batch)?,
        "bridge" => canonical::<postfiat_types::BridgeActionBatch>(&item.batch)?,
        "governance" => canonical::<postfiat_types::GovernanceActionBatch>(&item.batch)?,
        "shielded" => canonical::<postfiat_types::ShieldedActionBatch>(&item.batch)?,
        _ => return Err("unknown batch kind".into()),
    };
    let genesis = postfiat_storage::NodeStore::new(dir)
        .read_genesis()
        .map_err(|e| e.to_string())?;
    if block.batch_kind == "bridge" {
        postfiat_node::policy::check_bridge(&genesis, height).map_err(|e| e.to_string())?;
    }
    if block.block_height != height
        || item.batch.len() as u64 > transport_frame_limit(dir)
        || postfiat_node::batch_archive_payload_hash(
            &genesis,
            &block.batch_kind,
            &block.batch_id,
            &canonical_batch,
        )
        .map_err(|e| e.to_string())?
            != block.payload_hash
        || postfiat_node::proposal_payload_commitment(dir, block).map_err(|e| e.to_string())?
            != hash
    {
        return Err("prepared batch commitment mismatch".into());
    }
    Ok(())
}

pub(crate) fn retain(dir: &Path, hash: &str, proposal: &str, batch: &str) -> Result<(), String> {
    retain_vote(false, dir, hash, proposal, batch)
}

pub(crate) fn retain_vote(
    replay: bool,
    dir: &Path,
    hash: &str,
    proposal: &str,
    batch: &str,
) -> Result<(), String> {
    let item = Retained {
        proposal: serde_json::from_str(proposal).map_err(|e| e.to_string())?,
        batch: batch.into(),
    };
    let height = item.proposal.block_height;
    check(dir, height, hash, &item)?;
    let file = location(dir, height, hash)?;
    let bytes = serde_json::to_vec(&item).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > transport_frame_limit(dir) {
        return Err("prepared batch exceeds frame".into());
    }
    if replay && std::fs::read(&file).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    std::fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
    postfiat_storage::atomic_write(file, bytes).map_err(|e| e.to_string())
}

pub(super) fn signed(
    dir: &Path,
    topology: &NetworkTopology,
    from: &str,
    to: &str,
    schema: &str,
    topic: &str,
    body: String,
) -> Result<ValidatorLoopEnvelope, String> {
    let frame = frame_message(
        &network_domain_from_topology(topology),
        from,
        Some(to.into()),
        topic,
        body.as_bytes(),
    )
    .map_err(|e| e.to_string())?;
    let auth = sign_transport_envelope_auth(dir, topology, from, &frame)?;
    Ok(ValidatorLoopEnvelope {
        schema: schema.into(),
        topology_id: topology.topology_id.clone(),
        frame,
        auth: Some(auth),
        body_json: body,
    })
}

pub(super) fn serve(
    writer: &mut impl std::io::Write,
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    request: &ValidatorLoopEnvelope,
) -> Result<(), String> {
    let (height, hash): (u64, String) =
        serde_json::from_str(&request.body_json).map_err(|e| e.to_string())?;
    let file = location(dir, height, &hash)?;
    let bytes = read_bounded_transport_text(&file, transport_frame_limit(dir), "prepared batch")?;
    let digest = postfiat_crypto_provider::hash_hex(REPLY, bytes.as_bytes());
    let body =
        serde_json::to_string(&(&request.frame.message_id, digest)).map_err(|e| e.to_string())?;
    let reply = signed(
        dir,
        topology,
        local,
        &request.frame.from,
        REPLY,
        REPLY,
        body,
    )?;
    write_json_line(writer, &(reply, bytes))?;
    writer.flush().map_err(|e| e.to_string())
}

pub(super) fn receive(
    dir: &Path,
    topology: &NetworkTopology,
    request: &ValidatorLoopEnvelope,
    line: &str,
) -> Result<Retained, String> {
    let (reply, bytes): (ValidatorLoopEnvelope, String) =
        serde_json::from_str(line).map_err(|e| e.to_string())?;
    if reply.schema != REPLY
        || reply.frame.topic != REPLY
        || reply.topology_id != topology.topology_id
        || Some(&reply.frame.from) != request.frame.to.as_ref()
        || reply.frame.to.as_ref() != Some(&request.frame.from)
        || bytes.len() as u64 > transport_frame_limit(dir)
        || !verify_message_payload(
            &network_domain_from_topology(topology),
            &reply.frame,
            reply.body_json.as_bytes(),
        )
    {
        return Err("unexpected batch response".into());
    }
    validate_transport_envelope_auth(reply.auth.as_ref(), dir, topology, &reply.frame)?;
    let (id, digest): (String, String) =
        serde_json::from_str(&reply.body_json).map_err(|e| e.to_string())?;
    if id != request.frame.message_id
        || digest != postfiat_crypto_provider::hash_hex(REPLY, bytes.as_bytes())
    {
        return Err("batch reply binding mismatch".into());
    }
    let (height, hash): (u64, String) =
        serde_json::from_str(&request.body_json).map_err(|e| e.to_string())?;
    let item = serde_json::from_str(&bytes).map_err(|e| e.to_string())?;
    check(dir, height, &hash, &item)?;
    Ok(item)
}

pub(super) fn fetch(
    dir: &Path,
    topology: &NetworkTopology,
    local: &str,
    peer: &str,
    body: String,
    ms: u64,
) -> Result<Retained, String> {
    let target = topology.peer(peer).ok_or("unknown prepare voter")?;
    let req = signed(
        dir,
        topology,
        local,
        peer,
        PULL_SCHEMA,
        topic_for_schema(PULL_SCHEMA).unwrap(),
        body,
    )?;
    let deadline = Instant::now() + Duration::from_millis(ms);
    let stream = connect_transport_stream(
        &socket_address(&target.host, target.p2p_port),
        ms,
        "batch pull",
    )?;
    set_stream_timeout(&stream, ms)?;
    write_transport_frame(
        &mut standalone_transport_writer(&stream)?,
        &serde_json::to_string(&req).map_err(|e| e.to_string())?,
    )?;
    let line = read_transport_line_with_limit(
        &stream,
        "batch pull",
        Some(deadline),
        None,
        transport_frame_limit(dir) * 2 + 131072,
    )
    .map_err(TransportLineReadError::into_message)?;
    receive(dir, topology, &req, &line)
}

/// The loop has already validated the TC. Only contact signers of its
/// elected QC. A missing or invalid answer never permits a fresh proposal.
pub(super) fn recover(
    runtime: &LoopRuntime<'_>,
    tc: &BlockTimeoutCertificateFile,
    round: &Path,
) -> Option<(PathBuf, String)> {
    let high = tc.consensus_v2_certificate.as_ref()?.high_qc.as_ref()?;
    let hash = &high.block.payload_hash;
    let dir = &runtime.config.data_dir;
    let file = location(dir, tc.block_height, hash).ok()?;
    let save = |item: Retained| {
        let dest = round.join("recovered.json");
        postfiat_storage::atomic_write(&dest, item.batch).ok()?;
        Some((dest, item.proposal.batch_kind))
    };
    if let Ok(raw) =
        read_bounded_transport_text(&file, transport_frame_limit(dir), "local prepared batch")
    {
        if let Ok(item) = serde_json::from_str(&raw) {
            if check(dir, tc.block_height, hash, &item).is_ok() {
                return save(item);
            }
        }
    }
    let certificate = tc.consensus_v2_certificate.as_ref()?;
    let stored;
    let qc = if let Some(carried) = tc
        .consensus_v2_high_qcs
        .iter()
        .find(|q| q.certificate_id == high.certificate_id)
    {
        carried
    } else {
        stored =
            postfiat_node::read_stored_consensus_v2_qc(dir, &certificate.domain, high).ok()??;
        &stored
    };
    if postfiat_ordering_fast::consensus_v2_qc_ref(qc)
        .ok()?
        .ne(high)
    {
        return None;
    }
    let topology = read_topology_file(&runtime.config.topology_file).ok()?;
    let body = serde_json::to_string(&(tc.block_height, hash)).ok()?;
    let voters: Vec<_> = qc
        .votes
        .voters(&qc.validators)
        .filter(|p| *p != runtime.node_id)
        .collect();
    let budget = (runtime.timeout_ms(tc.view) / 2).clamp(1, 60_000);
    let deadline = Instant::now() + Duration::from_millis(budget);
    for (i, peer) in voters.iter().enumerate() {
        let remaining = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as u64;
        if remaining == 0 {
            break;
        }
        let ms = (remaining / (voters.len() - i) as u64).clamp(1, PULL_MS);
        if let Ok(item) = fetch(dir, &topology, &runtime.node_id, peer, body.clone(), ms) {
            runtime.event(
                "reproposal_batch_recovered",
                serde_json::json!({"height":tc.block_height,"signer":peer}),
            );
            return save(item);
        }
    }
    None
}
