//! Golden bytes for blocks of a chain without the block clock.
//!
//! Every hash and signed message a block is made of, for fixed inputs and
//! fixed keys, folded into one digest. `GOLDEN_DIGEST` was produced by running
//! this file, unchanged, on `main` at `cade001b2` (before the block clock
//! existed). Equality shows that a chain without `block_clock_activation_height`
//! produces exactly the bytes it produced before. The file uses only items that
//! exist on both sides, so it compiles on `main` as well.

use super::*;

/// Produced on `main` at `cade001b2`; see the module comment.
const GOLDEN_DIGEST: &str =
    "ca2dd3035ef41250ea3ea3a392ca63179bb23d7ed732dfcbbd671e1c6330defe56de0457abb63c2ef29f3eea7f64af09";

const GENESIS_JSON: &str = r#"{"chain_id":"postfiat-golden-test","protocol_version":1,"validator_count":4,"native_supply_atoms":1000000000,"replicated_state_v2_activation_height":0,"consensus_v2_activation_height":2}"#;

fn golden_keys(validators: &[String]) -> ValidatorKeyFile {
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
    }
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
