//! Read-only peer inventory and bounded certificate pulls for the current tip.
//! Inventory is only a hint. The normal apply path authenticates each payment.
use super::*;
use postfiat_types::{
    FastPayCertificateV1 as Certificate, FastPayRecoveryDecisionV1 as Decision,
    MAX_FASTPAY_PRE_STATE_EFFECTS_PER_BLOCK as LIMIT,
};
use std::sync::atomic::{AtomicBool, Ordering};

pub(super) const SCHEMA: &str = "postfiat-fastpay-pull-v1";
const TOPIC: &str = "fastpay_pull";
const PAGE: usize = 4;
const REQUEST_LIMIT: usize = 256 * 1024;
const INVENTORY_LIMIT: usize = 32 * 1024;
const TURN: Duration = Duration::from_secs(4);

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Id {
    lock: String,
    digest: String,
}

fn valid_ids(ids: &[Id], max: usize) -> bool {
    let mut seen = BTreeSet::new();
    ids.len() <= max
        && ids.iter().all(|id| {
            seen.insert(&id.lock)
                && [&id.lock, &id.digest].iter().all(|s| {
                    s.len() == 96
                        && s.bytes()
                            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                })
        })
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    schema: String,
    frame: FramedMessage,
    auth: TransportEnvelopeAuth,
    parent: String,
    want: Vec<Id>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    schema: String,
    request: String,
    node: String,
    inventory: Vec<Id>,
    certificates: Vec<Certificate>,
}

fn payload(topology: &NetworkTopology, parent: &str, want: &[Id]) -> Result<Vec<u8>, String> {
    serde_json::to_vec(&(SCHEMA, &topology.topology_id, parent, want)).map_err(|e| e.to_string())
}

fn pending(dir: &Path) -> Result<(String, Vec<(Id, Certificate)>), String> {
    let (parent, effects) =
        postfiat_node::pending_fastpay_for_peers(dir).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    for effect in effects {
        let (
            Decision::Confirmed {
                certificate_digest, ..
            },
            Some(cert),
        ) = (effect.decision, effect.certificate)
        else {
            return Err("incomplete pending payment".into());
        };
        entries.push((
            Id {
                lock: effect.lock_id,
                digest: certificate_digest,
            },
            cert,
        ));
    }
    Ok((parent, entries))
}

pub(super) fn serve(
    out: &mut impl std::io::Write,
    dir: &Path,
    topology: &NetworkTopology,
    status: &StatusReport,
    line: &str,
) -> Result<(), String> {
    if line.len() > REQUEST_LIMIT {
        return Err("FastPay request too large".into());
    }
    let req: Request = serde_json::from_str(line).map_err(|e| e.to_string())?;
    if req.schema != SCHEMA
        || req.frame.topic != TOPIC
        || req.frame.to.as_ref() != Some(&status.node_id)
        || topology.peer(&req.frame.from).is_none()
        || !valid_ids(&req.want, PAGE)
        || !verify_message_payload(
            &network_domain_from_topology(topology),
            &req.frame,
            &payload(topology, &req.parent, &req.want)?,
        )
    {
        return Err("invalid FastPay request".into());
    }
    validate_transport_envelope_auth(Some(&req.auth), dir, topology, &req.frame)?;
    let (parent, mut entries) = pending(dir)?;
    if parent != req.parent {
        return Err("FastPay tip changed".into());
    }
    let mut reply = Reply {
        schema: SCHEMA.into(),
        request: req.frame.message_id,
        node: status.node_id.clone(),
        inventory: vec![],
        certificates: vec![],
    };
    if req.want.is_empty() {
        reply.inventory = entries.into_iter().map(|(id, _)| id).collect();
    } else {
        for id in req.want {
            let i = entries
                .iter()
                .position(|(key, _)| *key == id)
                .ok_or("unknown pending payment")?;
            reply.certificates.push(entries.swap_remove(i).1);
            if serde_json::to_vec(&reply).map_err(|e| e.to_string())?.len() as u64
                >= MAX_TRANSPORT_FRAME_BYTES
            {
                reply.certificates.pop();
                break;
            }
        }
        if reply.certificates.is_empty() {
            return Err("payment exceeds transport limit".into());
        }
    }
    write_json_line(out, &reply)
}

fn check_reply(line: &str, target: &str, request: &str, want: &[Id]) -> Result<Reply, String> {
    let limit = if want.is_empty() {
        INVENTORY_LIMIT
    } else {
        MAX_TRANSPORT_FRAME_BYTES as usize
    };
    if line.len() > limit {
        return Err("FastPay reply too large".into());
    }
    let r: Reply = serde_json::from_str(line).map_err(|e| e.to_string())?;
    if r.schema != SCHEMA
        || r.request != request
        || r.node != target
        || !valid_ids(&r.inventory, LIMIT)
        || r.certificates.len() > want.len()
        || (!want.is_empty() && (r.certificates.is_empty() || !r.inventory.is_empty()))
    {
        return Err("unexpected FastPay reply".into());
    }
    for (id, c) in want.iter().zip(&r.certificates) {
        c.validate_commitment_shape()?;
        let digest = match c {
            Certificate::Transfer(t) => {
                postfiat_execution::fastpay_transfer_certificate_digest_v3(t)
            }
            Certificate::Unwrap(t) => postfiat_execution::fastpay_unwrap_certificate_digest_v3(t),
        }
        .map_err(|_| "invalid certificate")?;
        if c.recovery().lock_id != id.lock || digest != id.digest {
            return Err("different pending payment".into());
        }
    }
    Ok(r)
}

// Each successful application becomes part of the durable cursor. A
// restarted validator can resume from a non-contiguous subset too.
fn next_page(inventory: Vec<Id>, held: &[Id]) -> Vec<Id> {
    inventory
        .into_iter()
        .filter(|id| !held.iter().any(|key| key.lock == id.lock))
        .take(PAGE)
        .collect()
}

fn pull(dir: &Path, topology: &NetworkTopology, local: &str, target: &str) -> Result<bool, String> {
    let deadline = Instant::now() + TURN;
    let (parent, held) = pending(dir)?;
    let peer = topology.peer(target).ok_or("unknown peer")?;
    let ask = |want: Vec<Id>| -> Result<Reply, String> {
        let frame = frame_message(
            &network_domain_from_topology(topology),
            local,
            Some(target.into()),
            TOPIC,
            &payload(topology, &parent, &want)?,
        )
        .map_err(|e| e.to_string())?;
        let auth = sign_transport_envelope_auth(dir, topology, local, &frame)?;
        let req = Request {
            schema: SCHEMA.into(),
            frame,
            auth,
            parent: parent.clone(),
            want,
        };
        let json = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        let remaining = vote_request_step_timeout_ms(1500, Some(deadline))?;
        let mut stream = connect_transport_stream(
            &socket_address(&peer.host, peer.p2p_port),
            remaining,
            "FastPay pull",
        )?;
        let limit = if req.want.is_empty() {
            REQUEST_LIMIT as u64
        } else {
            MAX_TRANSPORT_FRAME_BYTES
        };
        let (line, _, _) =
            transport_vote_exchange_on_stream(&mut stream, &json, 1500, Some(deadline), limit)
                .map_err(TransportVoteExchangeError::into_message)?;
        check_reply(&line, target, &req.frame.message_id, &req.want)
    };
    let held = held.into_iter().map(|(id, _)| id).collect::<Vec<_>>();
    let missing = next_page(ask(vec![])?.inventory, &held);
    if missing.is_empty() {
        return Ok(false);
    }
    let reply = ask(missing)?;
    for cert in reply.certificates {
        if Instant::now() >= deadline {
            return Err("FastPay pull deadline".into());
        }
        postfiat_node::apply_fastpay_from_peer(dir, local, &parent, cert)
            .map_err(|e| e.to_string())?;
    }
    Ok(true)
}

pub(crate) fn run(dir: &Path, topology: &NetworkTopology, local: &str, stop: &AtomicBool) {
    let peers = topology
        .peers
        .iter()
        .filter(|p| p.node_id != local)
        .collect::<Vec<_>>();
    if peers.is_empty() {
        return;
    }
    let mut index = topology
        .peers
        .iter()
        .position(|p| p.node_id == local)
        .unwrap_or(0)
        % peers.len();
    let mut enabled_at = None;
    while !stop.load(Ordering::Acquire) {
        let result = (|| {
            let store = postfiat_storage::NodeStore::try_new(dir).map_err(|e| e.to_string())?;
            let hash = match store.read_chain_tip() {
                Ok(tip) => Some(tip.block_hash),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
                Err(e) => return Err(e.to_string()),
            };
            if enabled_at.as_ref().map(|(h, _)| h) != Some(&hash) {
                let enabled = store
                    .read_ledger()
                    .map_err(|e| e.to_string())?
                    .fastpay_recovery_policy
                    .is_some();
                enabled_at = Some((hash, enabled));
            }
            if !matches!(enabled_at, Some((_, true))) {
                return Ok(false);
            }
            let peer = peers[index];
            index = (index + 1) % peers.len();
            pull(dir, topology, local, &peer.node_id)
        })();
        // Never hold the store or a connection while waiting. Each turn visits
        // another peer even on a malformed response or a partial page.
        let ticks = match result {
            Ok(true) => 2,
            Err(_) => 10,
            Ok(false) => 40,
        };
        for _ in 0..ticks {
            if stop.load(Ordering::Acquire) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn every_pending_window_resumes_in_apply_order() {
    let ids = (1..=LIMIT)
        .map(|i| Id {
            lock: format!("{i:096x}"),
            digest: format!("{:096x}", LIMIT + i),
        })
        .collect::<Vec<_>>();
    let mut reply = Reply {
        schema: SCHEMA.into(),
        request: "r".repeat(96),
        node: "peer".into(),
        inventory: ids.clone(),
        certificates: vec![],
    };
    let encode = |r: &Reply| serde_json::to_string(r).unwrap();
    assert!(check_reply(&encode(&reply), "peer", &reply.request, &[]).is_ok());
    reply.inventory.push(ids[0].clone());
    assert!(check_reply(&encode(&reply), "peer", &reply.request, &[]).is_err());
    reply.inventory.truncate(2);
    reply.inventory[1] = ids[0].clone();
    assert!(check_reply(&encode(&reply), "peer", &reply.request, &[]).is_err());
    for missing in 0..=LIMIT {
        let mut held = ids[missing..].to_vec();
        for chunk in ids[..missing].chunks(PAGE) {
            let page = next_page(ids.clone(), &held);
            assert_eq!(page, chunk);
            held.extend(page);
        }
        assert!(next_page(ids.clone(), &held).is_empty());
    }
    assert_eq!(
        next_page(ids.clone(), &ids[1..3])[..2],
        [ids[0].clone(), ids[3].clone()]
    );
}
