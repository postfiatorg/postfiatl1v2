//! Export the live node's single-height projection and compare it with the compiled
//! ConsensusV2 model. The socket signer is a separate process, killed without shutdown.
use postfiat_crypto_provider::{hash_hex, hex_to_bytes, signature::SignatureScheme};
use postfiat_node::*;
use postfiat_ordering_fast::*;
use postfiat_types::{
    compact_vote::{CompactVote, CompactVoteDecodePolicy, CompactVoteSet, CompactVoteSetKind},
    CertificateVotes, ConsensusV2Domain,
    ConsensusV2Phase::*,
    ConsensusV2Proposal, ConsensusV2QcRef, ConsensusV2Round, ConsensusV2TimeoutCertificate,
    ConsensusV2TimeoutVote, ConsensusV2Vote,
};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

const LOCAL: &str = "validator-0";
const ZERO: ConsensusV2Round = ConsensusV2Round { height: 1, view: 0 };

struct Signer(Child);

impl Drop for Signer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        self.0.wait().unwrap();
    }
}

struct Node {
    data: PathBuf,
    guard: PathBuf,
    socket: PathBuf,
    domain: ConsensusV2Domain,
    validators: ConsensusV2ValidatorSet,
    prepared: Option<ConsensusV2QcRef>,
    // Resolve the sealed family's hash and message digest back to the exact signed input.
    messages: BTreeMap<String, (u64, u8)>,
    rows: Vec<String>,
}

impl Node {
    fn start(&self, first: bool) -> (Signer, SocketSignerRegistration) {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_postfiat-node"));
        cmd.arg("validator-signer-serve")
            .arg("--socket")
            .arg(&self.socket)
            .arg("--key-file")
            .arg(self.data.join(VALIDATOR_KEYS_FILE))
            .arg("--state-dir")
            .arg(&self.guard)
            .args([
                "--chain-id",
                &self.domain.chain_id,
                "--genesis-hash",
                &self.domain.genesis_hash,
            ])
            .arg("--allow-peer-uid")
            .arg(fs::metadata(&self.data).unwrap().uid().to_string());
        if first {
            cmd.arg("--initialize-state");
        }
        let process = Signer(cmd.stdout(std::process::Stdio::null()).spawn().unwrap());
        let wait = Duration::from_secs(10);
        let registration =
            register_validator_signer_socket(&self.socket, &self.data, LOCAL, wait, wait).unwrap();
        (process, registration)
    }

    fn remember(&mut self, bytes: &[u8], view: u64, block: u8) {
        self.messages.insert(
            hash_hex("postfiat.validator-signer.message.v1", bytes),
            (view, block),
        );
    }

    fn state(&self) -> String {
        let s = read_consensus_v2_safety_state(&self.data, &self.domain, 1).unwrap();
        let graph = read_consensus_v2_qc_graph(&self.data, &self.domain, &self.validators).unwrap();
        let view = |r: Option<ConsensusV2Round>| {
            r.map_or("-".into(), |r| {
                assert_eq!(r.height, 1);
                r.view.to_string()
            })
        };
        let qc = |q: Option<&ConsensusV2QcRef>| {
            q.map_or("-".into(), |q| {
                let cert = graph
                    .resolve_verified(&self.domain, &self.validators, q)
                    .unwrap();
                assert_eq!(cert.phase, Prepare);
                assert_eq!(cert.round, ZERO);
                assert_eq!(Some(q), self.prepared.as_ref());
                format!("{}.1", q.round.view)
            })
        };

        let sealed: Value =
            serde_json::from_slice(&fs::read(self.guard.join("state.json")).unwrap()).unwrap();
        let mut families = sealed["state"]["families"].as_object().unwrap().clone();
        let key = hex_to_bytes(&self.validators.validators[0].public_key_hex).unwrap();
        let mut mark = |context: &[u8], phase: &str| {
            let id = hash_hex(
                "postfiat.validator-signer.family.v1",
                &serde_json::to_vec(&(
                    &key,
                    context,
                    &self.domain.chain_id,
                    &self.domain.genesis_hash,
                    phase,
                ))
                .unwrap(),
            );
            families.remove(&id).map_or("-".into(), |m| {
                let (v, b) = self.messages[m["message"].as_str().unwrap()];
                assert_eq!(m["height"], 1);
                assert_eq!(m["view"], v);
                format!("{v}.{b}")
            })
        };
        let mut fields = vec![
            view(s.highest_prepare_round),
            view(s.highest_precommit_round),
            view(s.highest_timeout_round),
            qc(s.locked_qc.as_ref()),
            qc(s.high_qc.as_ref()),
            mark(CONSENSUS_V2_VOTE_CONTEXT, "prepare"),
            mark(CONSENSUS_V2_VOTE_CONTEXT, "precommit"),
            mark(CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT, "precommit"),
        ];
        assert!(families.is_empty());
        let mut stored = vec![];
        let dir = self.data.join(CONSENSUS_V2_SAFETY_DIR);
        if dir.exists() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.to_str().unwrap().ends_with(".timeout-vote.json") {
                    let t: ConsensusV2TimeoutVote =
                        serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
                    assert_eq!(t.validator, LOCAL);
                    assert_eq!(t.phase, Precommit);
                    verify_consensus_v2_timeout_vote(&self.domain, &self.validators, &t, &graph)
                        .unwrap();
                    stored.push(format!("{}:{}", t.round.view, qc(t.high_qc.as_ref())));
                }
            }
        }
        stored.sort();
        fields.push(stored.join("+"));
        fields.join(",")
    }

    fn record(
        &mut self,
        action: &str,
        run: impl FnOnce(&mut Self) -> std::io::Result<&'static str>,
    ) {
        let before = self.state();
        let decision = match run(self) {
            Ok(value) => value.to_owned(),
            Err(e) => {
                let error = e.to_string();
                let error = error
                    .strip_prefix("validator_signer_sign_failed: ")
                    .unwrap_or(&error);
                match error.split(':').next().unwrap() {
                    "validator_signer_double_sign" => "double".into(),
                    "validator_signer_stale_round" => "stale".into(),
                    "validator_signer_unreachable" => "unreachable".into(),
                    _ => error
                        .strip_prefix("consensus v2 prepare authorization: ")
                        .or_else(|| error.strip_prefix("consensus v2 precommit authorization: "))
                        .or_else(|| error.strip_prefix("consensus v2 timeout authorization: "))
                        .unwrap_or(error)
                        .to_string(),
                }
            }
        };
        self.rows
            .push(format!("{before}|{action}|{decision}|{}", self.state()));
    }

    fn guard_prepare(&mut self, vote: &ConsensusV2Vote, block: u8) {
        let bytes = consensus_v2_vote_signing_bytes(vote).unwrap();
        self.record(&format!("guard {} {block}", vote.round.view), |node| {
            validator_signer_for(&node.socket)?.sign(LOCAL, CONSENSUS_V2_VOTE_CONTEXT, &bytes)?;
            node.remember(&bytes, vote.round.view, block);
            Ok("signed")
        });
    }

    fn replay(&mut self, original: &ConsensusV2TimeoutVote) {
        self.record("timeout 0 false", |node| {
            // An attempt to sign again cannot succeed with this nonexistent key path.
            let replay = create_consensus_v2_timeout_vote(
                &node.data,
                ZERO,
                &node.data.join("absent"),
                LOCAL,
            )?;
            assert_eq!(&replay, original);
            Ok("replay")
        });
    }
}

fn export(root: &Path) -> Vec<String> {
    let dirs = [0, 1, 2, 3].map(|i| root.join(format!("validator-{i}")));
    let mut parent = String::new();
    for (i, dir) in dirs.iter().enumerate() {
        let status = init_consensus_v2(InitConsensusV2Options {
            data_dir: dir.clone(),
            chain_id: "lean-conformance".into(),
            node_id: format!("validator-{i}"),
            validator_count: 4,
            activation_height: 1,
            storage_activation_height: None,
        })
        .unwrap();
        if i == 0 {
            parent = status.block_tip_hash;
        } else {
            for name in [VALIDATOR_KEYS_FILE, VALIDATOR_REGISTRY_FILE] {
                fs::copy(dirs[0].join(name), dir.join(name)).unwrap();
            }
        }
    }
    let (domain, validators) = live_consensus_v2_context(&dirs[0]).unwrap();
    let mut node = Node {
        data: dirs[0].clone(),
        guard: root.join("guard"),
        socket: root.join("signer.sock"),
        domain: domain.clone(),
        validators: validators.clone(),
        prepared: None,
        messages: BTreeMap::new(),
        rows: vec![],
    };
    let keys = dirs[0].join(VALIDATOR_KEYS_FILE);
    let proposal = |view, byte: &str, tc: Option<&ConsensusV2TimeoutCertificate>| {
        let block = BlockProposalFile {
            schema: "postfiat.block_proposal.v1".into(),
            chain_id: domain.chain_id.clone(),
            genesis_hash: domain.genesis_hash.clone(),
            protocol_version: domain.protocol_version,
            block_height: 1,
            view,
            parent_hash: parent.clone(),
            proposer: leader_for_view(&validators.validator_ids(), 1, view).unwrap(),
            batch_kind: "transparent".into(),
            batch_id: byte.repeat(48),
            payload_hash: byte.repeat(48),
            state_root: byte.repeat(48),
            bridge_exit_root: None,
            pftl_uniswap_receipt_root: None,
            external_lane_export_root: None,
            block_time_ms: None,
            late_votes: vec![],
            receipt_count: 0,
            receipt_ids: vec![],
            fastpay_pre_state_effects: vec![],
            signature: None,
        };
        create_consensus_v2_proposal_for_block(&dirs[0], &block, tc, &keys).unwrap()
    };
    let a = proposal(0, "11", None);
    let b = proposal(0, "22", None);
    // Stage peer evidence before registering the local socket, which disables file signers.
    let mut votes = Vec::new();
    for (i, dir) in dirs.iter().enumerate().take(3).skip(1) {
        votes.push(
            create_consensus_v2_prepare_vote(dir, &a, None, &keys, &format!("validator-{i}"))
                .unwrap(),
        );
    }
    let other_timeouts = dirs
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, dir)| {
            create_consensus_v2_timeout_vote(dir, ZERO, &keys, &format!("validator-{i}")).unwrap()
        })
        .collect();
    let tc = certify_consensus_v2_timeouts(
        &domain,
        &validators,
        ZERO,
        Precommit,
        other_timeouts,
        &ConsensusV2QcGraph::default(),
        None,
    )
    .unwrap();
    let unlocked = proposal(1, "22", Some(&tc));
    let locked = proposal(1, "11", Some(&tc));
    assert_eq!(unlocked.block, b.block);
    assert_eq!(locked.block, a.block);

    let mut live = Some(node.start(true));
    let restart = |n: &mut Node, live: &mut Option<_>| {
        n.record("restart", |n| {
            drop(live.take());
            *live = Some(n.start(false));
            Ok("reopened")
        });
    };
    let prepare =
        |n: &mut Node, p: &ConsensusV2Proposal, tc: Option<&ConsensusV2TimeoutCertificate>, id| {
            let mut vote = None;
            n.record(&format!("prepare {} {id}", p.round.view), |n| {
                let signed = create_consensus_v2_prepare_vote(&n.data, p, tc, &n.socket, LOCAL)?;
                assert_eq!(signed.block.as_ref(), Some(&p.block));
                assert_eq!(signed.round, p.round);
                assert_eq!(signed.phase, Prepare);
                assert_eq!(signed.validator, LOCAL);
                n.remember(
                    &consensus_v2_vote_signing_bytes(&signed).unwrap(),
                    p.round.view,
                    id,
                );
                vote = Some(signed);
                Ok("signed")
            });
            vote
        };
    let first = prepare(&mut node, &a, None, 1).unwrap();
    prepare(&mut node, &b, None, 2);
    restart(&mut node, &mut live);
    // Try the conflict first so an exact retry cannot restore a forgotten mark.
    let mut conflict = first.clone();
    conflict.block = Some(b.block.clone());
    node.guard_prepare(&conflict, 2);
    node.guard_prepare(&first, 1);

    votes.push(first.clone());
    let certify = |set: &ConsensusV2ValidatorSet| {
        certify_consensus_v2_votes(
            &domain,
            set,
            ZERO,
            Prepare,
            Some(a.block.clone()),
            votes.clone(),
        )
        .unwrap()
    };
    let qc = certify(&validators);
    node.prepared = Some(consensus_v2_qc_ref(&qc).unwrap());
    let mut compact = validators.clone();
    compact.compact_vote_activation_height = Some(1);
    let mut signed = certify(&compact);
    let CertificateVotes::Compact { vote_set } = &mut signed.votes else {
        panic!("legacy QC")
    };
    *vote_set = CompactVoteSet::decode(&vote_set.encode().unwrap()).unwrap();
    assert_eq!(vote_set.kind, CompactVoteSetKind::Prepare);
    assert_eq!(vote_set.committee_size, 4);
    assert_eq!(vote_set.votes.len(), 3);
    for (position, vote) in vote_set.votes.iter().enumerate() {
        assert_eq!(usize::from(vote.signer_position), position);
        assert_eq!(vote.scheme, SignatureScheme::MlDsa65);
    }
    for activation in [1, 2] {
        compact.compact_vote_activation_height = Some(activation);
        node.record(&format!("compact-qc {activation}"), |_| {
            verify_consensus_v2_qc(&domain, &compact, &signed).map_err(std::io::Error::other)?;
            Ok("verified")
        });
    }

    let precommit = |n: &mut Node| {
        let vote = create_consensus_v2_precommit_vote(&n.data, &qc, &n.socket, LOCAL)?;
        assert_eq!(vote.block, qc.block);
        assert_eq!(vote.round, qc.round);
        assert_eq!(vote.phase, Precommit);
        assert_eq!(vote.validator, LOCAL);
        n.remember(&consensus_v2_vote_signing_bytes(&vote).unwrap(), 0, 1);
        Ok("signed")
    };
    node.record("precommit 0 1", precommit);
    assert_eq!(
        read_stored_consensus_v2_qc(&node.data, &domain, &consensus_v2_qc_ref(&qc).unwrap())
            .unwrap()
            .as_ref(),
        Some(&qc)
    );
    restart(&mut node, &mut live);
    node.record("precommit 0 1", precommit);
    let mut original = None;
    node.record("timeout 0 false", |n| {
        let vote = create_consensus_v2_timeout_vote(&n.data, ZERO, &n.socket, LOCAL)?;
        assert_eq!(vote.high_qc, n.prepared);
        assert_eq!(vote.round, ZERO);
        assert_eq!(vote.validator, LOCAL);
        n.remember(
            &consensus_v2_timeout_vote_signing_bytes(&vote).unwrap(),
            0,
            1,
        );
        original = Some(vote);
        Ok("signed")
    });
    let original = original.unwrap();
    restart(&mut node, &mut live);
    node.replay(&original);

    prepare(&mut node, &unlocked, Some(&tc), 2);
    prepare(&mut node, &locked, Some(&tc), 1);
    node.guard_prepare(&first, 1);

    // Leave the registered socket pointing at a dead signer. The node writes its
    // mark before the RPC, but has no signed timeout to persist or replay.
    let (child, registration) = live.take().unwrap();
    drop(child);
    let timeout = |n: &mut Node| {
        create_consensus_v2_timeout_vote(
            &n.data,
            ConsensusV2Round { height: 1, view: 1 },
            &n.socket,
            LOCAL,
        )?;
        Ok("signed")
    };
    node.record("timeout 1 true", timeout);
    drop(registration);
    restart(&mut node, &mut live);
    node.record("timeout 1 false", timeout);
    node.replay(&original);
    node.rows
}

fn codec_row(v2: bool, root: bool, size: u16, fault: &str) -> String {
    let policy = CompactVoteDecodePolicy::for_profile(root, true, v2);
    let set = CompactVoteSet {
        kind: CompactVoteSetKind::Prepare,
        committee_root: [7; 48],
        committee_size: size,
        votes: vec![CompactVote {
            signer_position: 0,
            scheme: SignatureScheme::MlDsa65,
            signature: vec![42; 3309],
        }],
    };
    let encoded = set.encode_with_policy(policy);
    let ok = encoded.is_ok();
    let mut bytes = encoded.unwrap_or_else(|_| {
        let mut wire = set.encode().unwrap();
        wire.splice(0..1, [2, 1]);
        wire
    });
    match fault {
        "ok" => (),
        "profile" => bytes[1] = 9,
        "version" => bytes[0] = 3,
        "position" => bytes[56] = 1,
        "root" => bytes[3] = 8,
        "short" => {
            bytes.pop();
        }
        "extra" => bytes.push(0),
        _ => unreachable!(),
    }
    let ids: Vec<_> = (0..size).map(|i| format!("v{i:04}")).collect();
    let result = match CompactVoteSet::decode_with_policy(&bytes, policy) {
        Err(_) => "decode-error",
        Ok(decoded) => {
            assert_eq!(decoded.encode_with_policy(policy).unwrap(), bytes);
            if decoded
                .check_slot_with_policy(set.kind, &"07".repeat(48), &ids, policy)
                .is_ok()
            {
                "ok"
            } else {
                "slot-error"
            }
        }
    };
    let wire = bytes
        .iter()
        .map(u8::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        "-|codec {v2} {root} {size} {fault} {wire}|{}:{}:{ok}:{result}|-",
        policy.version, policy.max_committee
    )
}

#[test]
fn rust_trace_matches_lean_and_mutations_are_rejected() {
    let root = tempfile::tempdir().unwrap();
    fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let mut rows = export(root.path());
    for (v2, root, size) in [
        (false, false, 1),
        (false, true, 65),
        (true, false, 64),
        (true, false, 65),
        (true, true, 35),
        (true, true, 36),
    ] {
        rows.push(codec_row(v2, root, size, "ok"));
    }
    for fault in [
        "ok", "profile", "version", "position", "root", "short", "extra",
    ] {
        rows.push(codec_row(true, true, 1, fault));
    }
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/lean/consensus-v2");
    let build = Command::new("lake")
        .current_dir(&package)
        .args(["build", "--wfail", "consensus_v2_check"])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let trace = root.path().join("consensus.trace");
    let check = |data: &str| {
        fs::write(&trace, data).unwrap();
        Command::new(package.join(".lake/build/bin/consensus_v2_check"))
            .arg("--trace")
            .arg(&trace)
            .output()
            .unwrap()
    };
    let actual = rows.join("\n") + "\n";
    if let Some(path) = std::env::var_os("CONSENSUS_V2_TRACE") {
        fs::write(path, &actual).unwrap();
    }
    let result = check(&actual);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8(result.stdout).unwrap().trim(),
        format!("matched {} transitions", rows.len())
    );
    for (from, to) in [
        ("|guard 0 2|double|", "|guard 0 2|signed|"),
        ("|restart|reopened|0,0,-,0.1,", "|restart|reopened|0,0,-,-,"),
    ] {
        let row = rows.iter().position(|s| s.contains(from)).unwrap() + 1;
        let bad = check(&actual.replacen(from, to, 1));
        let error = String::from_utf8(bad.stderr).unwrap();
        assert!(
            !bad.status.success() && error.contains(&format!("trace mismatch at row {row}:")),
            "{error}"
        );
    }
    println!(
        "consensus-v2 differential oracle passed ({} transitions, 2 mutations rejected)",
        rows.len()
    );
}
