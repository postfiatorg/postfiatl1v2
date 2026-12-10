//! Golden bytes for blocks of a chain without the block clock.
//!
//! Every hash and signed message a block is made of, for fixed inputs and
//! fixed keys, folded into one digest: header, proposal and certificate file
//! JSON, block and proposal hashes, signed messages, certificate votes and ids,
//! consensus v2 block ids, vote, timeout and proposal signing bytes, QC and TC
//! JSON and ids, and a status report. `GOLDEN_DIGEST` was produced by running
//! this file, unchanged, on `main` at `fbe1c32c7` (before the block clock
//! existed). Equality shows that a chain without `block_clock_activation_height`
//! produces exactly the bytes it produced before. The file uses only items that
//! exist on both sides, so it compiles on `main` as well.

use super::*;

/// Produced on `main` at `fbe1c32c7`; see the module comment.
const GOLDEN_DIGEST: &str =
    "7a363e89eae89478f8b4bdbf2e4079f47e642e1241887771f7bb938eb2bf5d581aa3fa49f4140329fba2873d0361bc90";

const GENESIS_JSON: &str = r#"{"chain_id":"postfiat-golden-test","protocol_version":1,"validator_count":4,"native_supply_atoms":1000000000,"replicated_state_v2_activation_height":0,"consensus_v2_activation_height":2}"#;

pub(crate) fn golden_keys(validators: &[String]) -> ValidatorKeyFile {
    ValidatorKeyFile {
        validators: validators
            .iter()
            .enumerate()
            .map(|(index, node_id)| {
                let pair = postfiat_crypto_provider::ml_dsa_65_keygen_from_seed(
                    &[u8::try_from(index).expect("small index") + 1; 32],
                );
                ValidatorKeyRecord {
                    node_id: node_id.clone(),
                    algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                    public_key_hex: postfiat_crypto_provider::bytes_to_hex(&pair.public_key),
                    private_key_hex: postfiat_crypto_provider::bytes_to_hex(&pair.private_key),
                }
            })
            .collect(),
    }
}

/// One block per root combination the chain has used: none, bridge exit,
/// bridge exit and PFTL-Uniswap, and all three with the lane export root.
fn golden_block_json(height: u64, roots: usize) -> String {
    let root = |byte: char| format!("\"{}\"", byte.to_string().repeat(96));
    let bridge = if roots >= 1 {
        root('b')
    } else {
        "null".to_string()
    };
    let uniswap = if roots >= 2 {
        root('c')
    } else {
        "null".to_string()
    };
    let export = if roots >= 3 {
        root('e')
    } else {
        "null".to_string()
    };
    format!(
        r#"{{"header":{{"height":{height},"view":1,"parent_hash":"{parent}","proposer":"validator-{proposer}","batch_kind":"transparent","batch_id":"{batch}","state_root":"{state}","bridge_exit_root":{bridge},"pftl_uniswap_receipt_root":{uniswap},"external_lane_export_root":{export},"receipt_count":2,"certificate_id":"","certificate":{{"validators":[],"quorum":0,"registry_root":"","votes":[]}},"block_hash":""}},"receipt_ids":["{r1}","{r2}"]}}"#,
        parent = "a".repeat(96),
        proposer = (height + 1) % 4,
        batch = "d".repeat(96),
        state = "f".repeat(96),
        r1 = "1".repeat(96),
        r2 = "2".repeat(96),
    )
}

fn golden_proposal_json(height: u64, roots: usize) -> String {
    let root = |byte: char| format!("\"{}\"", byte.to_string().repeat(96));
    let bridge = if roots >= 1 {
        root('b')
    } else {
        "null".to_string()
    };
    let uniswap = if roots >= 2 {
        root('c')
    } else {
        "null".to_string()
    };
    let export = if roots >= 3 {
        root('e')
    } else {
        "null".to_string()
    };
    let genesis: Genesis = serde_json::from_str(GENESIS_JSON).expect("golden genesis");
    format!(
        r#"{{"schema":"{schema}","chain_id":"{chain}","genesis_hash":"{genesis_hash}","protocol_version":1,"block_height":{height},"view":1,"parent_hash":"{parent}","proposer":"validator-{proposer}","batch_kind":"transparent","batch_id":"{batch}","payload_hash":"{payload}","state_root":"{state}","bridge_exit_root":{bridge},"pftl_uniswap_receipt_root":{uniswap},"external_lane_export_root":{export},"receipt_count":2,"receipt_ids":["{r1}","{r2}"]}}"#,
        schema = BLOCK_PROPOSAL_FILE_SCHEMA,
        chain = genesis.chain_id,
        genesis_hash = genesis_hash(&genesis),
        parent = "a".repeat(96),
        proposer = (height + 1) % 4,
        batch = "d".repeat(96),
        payload = "9".repeat(96),
        state = "f".repeat(96),
        r1 = "1".repeat(96),
        r2 = "2".repeat(96),
    )
}

fn golden_digest() -> (String, Vec<String>) {
    let genesis: Genesis = serde_json::from_str(GENESIS_JSON).expect("golden genesis");
    let validators = (0..4)
        .map(|index| format!("validator-{index}"))
        .collect::<Vec<_>>();
    let keys = golden_keys(&validators);
    let registry =
        validator_registry_from_keys_for_validators(&keys, &validators).expect("registry");
    let registry_root = validator_registry_root(&registry, &validators).expect("registry root");
    let consensus_validators = postfiat_ordering_fast::ConsensusV2ValidatorSet::try_new(
        registry
            .validators
            .iter()
            .map(|record| postfiat_ordering_fast::ConsensusV2Validator {
                validator_id: record.node_id.clone(),
                public_key_hex: record.public_key_hex.clone(),
            })
            .collect(),
    )
    .expect("consensus validators");
    let domain = postfiat_ordering_fast::consensus_v2_domain(
        genesis.chain_id.clone(),
        genesis_hash(&genesis),
        genesis.protocol_version,
        1,
        &consensus_validators,
    );
    let mut parts = vec![
        genesis.to_json().expect("genesis json"),
        genesis_hash(&genesis),
    ];
    for height in 1..=4u64 {
        let roots = usize::try_from(height - 1).expect("small");
        let mut block: BlockRecord =
            serde_json::from_str(&golden_block_json(height, roots)).expect("golden block");
        let (certificate_id, certificate) = {
            let evidence = BlockEvidence::from_block(&block);
            block_certificate(&genesis, &evidence, &keys, &validators).expect("certificate")
        };
        block.header.certificate_id = certificate_id.clone();
        block.header.certificate = certificate;
        let evidence = BlockEvidence::from_block(&block);
        block.header.block_hash = block_hash(&genesis, &evidence, &certificate_id).expect("hash");
        let evidence = BlockEvidence::from_block(&block);
        parts.push(
            String::from_utf8(
                block_certificate_vote_message(
                    &genesis,
                    &evidence,
                    "validator-0",
                    true,
                    &registry_root,
                )
                .expect("vote message"),
            )
            .expect("utf8"),
        );
        parts.push(
            block_proposal_hash_from_evidence(&genesis, &evidence, &"9".repeat(96))
                .expect("proposal hash from evidence"),
        );
        parts.push(serde_json::to_string(&block).expect("block json"));
        let proposal: BlockProposalFile =
            serde_json::from_str(&golden_proposal_json(height, roots)).expect("golden proposal");
        parts.push(block_proposal_hash(&proposal).expect("proposal hash"));
        parts.push(
            String::from_utf8(block_proposal_signature_message(&proposal).expect("message"))
                .expect("utf8"),
        );
        parts.push(serde_json::to_string(&proposal).expect("proposal json"));
        let block_ref = match roots {
            0 => postfiat_ordering_fast::consensus_v2_block_ref(
                &domain,
                height,
                "a".repeat(96),
                "9".repeat(96),
                "f".repeat(96),
            ),
            1 => postfiat_ordering_fast::consensus_v2_block_ref_with_bridge_exit_root(
                &domain,
                height,
                "a".repeat(96),
                "9".repeat(96),
                "f".repeat(96),
                "b".repeat(96),
            ),
            2 => postfiat_ordering_fast::consensus_v2_block_ref_with_commitment_roots(
                &domain,
                height,
                "a".repeat(96),
                "9".repeat(96),
                "f".repeat(96),
                Some("b".repeat(96)),
                "c".repeat(96),
            ),
            _ => postfiat_ordering_fast::consensus_v2_block_ref_with_external_lane_export_root(
                &domain,
                height,
                "a".repeat(96),
                "9".repeat(96),
                "f".repeat(96),
                Some("b".repeat(96)),
                Some("c".repeat(96)),
                "e".repeat(96),
            ),
        }
        .expect("consensus v2 block ref");
        parts.push(serde_json::to_string(&block_ref).expect("block ref json"));
        let vote = postfiat_types::ConsensusV2Vote {
            schema: postfiat_types::CONSENSUS_V2_VOTE_SCHEMA.to_string(),
            domain: domain.clone(),
            round: postfiat_types::ConsensusV2Round { height, view: 1 },
            phase: postfiat_types::ConsensusV2Phase::Prepare,
            block: Some(block_ref),
            validator: "validator-0".to_string(),
            signature: postfiat_types::ConsensusV2Signature {
                algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                signer: "validator-0".to_string(),
                public_key_hex: registry.validators[0].public_key_hex.clone(),
                signature_hex: "00".to_string(),
            },
        };
        parts.push(postfiat_crypto_provider::bytes_to_hex(
            &postfiat_ordering_fast::consensus_v2_vote_signing_bytes(&vote).expect("vote bytes"),
        ));
        let block_ref = vote.block.clone().expect("block ref");
        // A quorum certificate over the block, every vote signed with a seed
        // derived from its bytes so the signatures, and the id, are fixed.
        let seeded = |message: &[u8], context: &[u8], index: usize| {
            let seed: [u8; 32] = postfiat_crypto_provider::hash_bytes("golden.seed", message)[..32]
                .try_into()
                .expect("seed");
            postfiat_crypto_provider::bytes_to_hex(
                &postfiat_crypto_provider::ml_dsa_65_sign_with_context_seed(
                    &postfiat_crypto_provider::hex_to_bytes(
                        &keys.validators[index].private_key_hex,
                    )
                    .expect("key"),
                    message,
                    context,
                    &seed,
                )
                .expect("sign"),
            )
        };
        let votes = (0..4)
            .map(|index| {
                let mut vote = vote.clone();
                vote.validator = validators[index].clone();
                vote.signature.signer = validators[index].clone();
                vote.signature.public_key_hex = registry.validators[index].public_key_hex.clone();
                let bytes = postfiat_ordering_fast::consensus_v2_vote_signing_bytes(&vote)
                    .expect("vote bytes");
                vote.signature.signature_hex = seeded(
                    &bytes,
                    postfiat_ordering_fast::CONSENSUS_V2_VOTE_CONTEXT,
                    index,
                );
                vote
            })
            .collect::<Vec<_>>();
        let qc = postfiat_ordering_fast::certify_consensus_v2_votes(
            &domain,
            &consensus_validators,
            postfiat_types::ConsensusV2Round { height, view: 1 },
            postfiat_types::ConsensusV2Phase::Prepare,
            Some(block_ref.clone()),
            votes,
        )
        .expect("quorum certificate");
        parts.push(serde_json::to_string(&qc).expect("qc json"));
        let timeouts = (0..4)
            .map(|index| {
                let mut timeout = postfiat_types::ConsensusV2TimeoutVote {
                    schema: postfiat_types::CONSENSUS_V2_TIMEOUT_VOTE_SCHEMA.to_string(),
                    domain: domain.clone(),
                    round: postfiat_types::ConsensusV2Round { height, view: 1 },
                    phase: postfiat_types::ConsensusV2Phase::Precommit,
                    high_qc: None,
                    validator: validators[index].clone(),
                    signature: postfiat_types::ConsensusV2Signature {
                        algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                        signer: validators[index].clone(),
                        public_key_hex: registry.validators[index].public_key_hex.clone(),
                        signature_hex: "00".to_string(),
                    },
                };
                let bytes =
                    postfiat_ordering_fast::consensus_v2_timeout_vote_signing_bytes(&timeout)
                        .expect("timeout bytes");
                timeout.signature.signature_hex = seeded(
                    &bytes,
                    postfiat_ordering_fast::CONSENSUS_V2_TIMEOUT_VOTE_CONTEXT,
                    index,
                );
                timeout
            })
            .collect::<Vec<_>>();
        parts.push(postfiat_crypto_provider::bytes_to_hex(
            &postfiat_ordering_fast::consensus_v2_timeout_vote_signing_bytes(&timeouts[0])
                .expect("timeout bytes"),
        ));
        let tc = postfiat_ordering_fast::certify_consensus_v2_timeouts(
            &domain,
            &consensus_validators,
            postfiat_types::ConsensusV2Round { height, view: 1 },
            postfiat_types::ConsensusV2Phase::Precommit,
            timeouts,
            &postfiat_ordering_fast::ConsensusV2QcGraph::default(),
            None,
        )
        .expect("timeout certificate");
        parts.push(serde_json::to_string(&tc).expect("tc json"));
        let consensus_proposal = postfiat_types::ConsensusV2Proposal {
            schema: postfiat_types::CONSENSUS_V2_PROPOSAL_SCHEMA.to_string(),
            domain: domain.clone(),
            round: postfiat_types::ConsensusV2Round { height, view: 1 },
            block: block_ref,
            valid_qc: None,
            timeout_certificate_id: None,
            proposer: validators[0].clone(),
            signature: postfiat_types::ConsensusV2Signature {
                algorithm_id: postfiat_crypto_provider::ML_DSA_65_ALGORITHM.to_string(),
                signer: validators[0].clone(),
                public_key_hex: registry.validators[0].public_key_hex.clone(),
                signature_hex: "00".to_string(),
            }
            .into(),
        };
        parts.push(postfiat_crypto_provider::bytes_to_hex(
            &postfiat_ordering_fast::consensus_v2_proposal_signing_bytes(&consensus_proposal)
                .expect("proposal bytes"),
        ));
        parts.push(
            postfiat_ordering_fast::consensus_v2_proposal_id(&consensus_proposal)
                .expect("proposal id"),
        );
        let certificate_file: BlockCertificateFile = serde_json::from_value(serde_json::json!({
            "schema": BLOCK_CERTIFICATE_FILE_SCHEMA,
            "chain_id": genesis.chain_id,
            "genesis_hash": genesis_hash(&genesis),
            "protocol_version": genesis.protocol_version,
            "block_height": height,
            "view": 1,
            "proposer": block.header.proposer,
            "block_hash": block.header.block_hash,
            "proposal_hash": "9".repeat(96),
            "certificate_id": block.header.certificate_id,
            "certificate": block.header.certificate,
        }))
        .expect("certificate file");
        parts.push(serde_json::to_string(&certificate_file).expect("certificate file json"));
    }
    let status: StatusReport = serde_json::from_value(serde_json::json!({
        "chain_id": genesis.chain_id,
        "genesis_hash": genesis_hash(&genesis),
        "protocol_version": 1,
        "rpc_schema": "postfiat-local-rpc-v1",
        "build_git_revision": "golden",
        "build_profile": "test",
        "validator_count": 4,
        "node_id": "validator-0",
        "status": "running",
        "last_run_unix": 7,
        "state_root": "f".repeat(96),
        "block_height": 4,
        "block_tip_hash": "a".repeat(96),
        "mempool_pending": 0
    }))
    .expect("status");
    parts.push(status.to_json().expect("status json"));
    let digest = postfiat_crypto_provider::hash_hex(
        "postfiat.block_format_golden.v1",
        parts.join("\n").as_bytes(),
    );
    (digest, parts)
}

#[test]
fn a_chain_without_the_block_clock_makes_the_bytes_it_made_before() {
    let (digest, parts) = golden_digest();
    eprintln!("GOLDEN_DIGEST {digest} over {} parts", parts.len());
    assert_eq!(digest, GOLDEN_DIGEST);
}
