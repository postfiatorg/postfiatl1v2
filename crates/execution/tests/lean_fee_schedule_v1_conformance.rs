use postfiat_execution::fee_schedule_v1::{
    minimum_fee_v1, tx_proof_units_v1, SigScheme, TxFamily::*, TxMetrics,
};
use std::{fs, path::Path, process::Command};

#[test]
fn fee_schedule_v1_rust_trace_matches_lean() {
    let metrics = TxMetrics::new;
    let cert = TxMetrics {
        quorum_votes: 5,
        input_count: 1,
        output_count: 1,
        ..metrics(FastPayCert, 48_577)
    };
    let unwrap = TxMetrics {
        quorum_votes: 5,
        input_count: 1,
        ..metrics(FastPayUnwrap, 44_696)
    };
    let lane = TxMetrics {
        quorum_votes: 5,
        creation_reserve: 10,
        ..metrics(FastLaneCertificate, 65_536)
    };
    let vectors = [
        ("fastlane_certificate", lane),
        (
            "fastlane_dual",
            TxMetrics {
                sig_scheme: SigScheme::SlhDsaRootWithEveryday,
                ..lane
            },
        ),
        ("transparent", metrics(TransparentTransfer, 11_022)),
        (
            "everyday",
            TxMetrics {
                sig_scheme: SigScheme::MlDsa87,
                ..metrics(TransparentTransfer, 14_986)
            },
        ),
        (
            "root_payment",
            TxMetrics {
                sig_scheme: SigScheme::SlhDsaRootWithEveryday,
                ..metrics(TransparentTransfer, 69_684)
            },
        ),
        ("fastpay_cert_unpruned", cert),
        (
            "fastpay_cert_pruned",
            TxMetrics {
                fastpay_pruning_active: true,
                ..cert
            },
        ),
        ("fastpay_unwrap_unpruned", unwrap),
        (
            "fastpay_unwrap_pruned",
            TxMetrics {
                fastpay_pruning_active: true,
                ..unwrap
            },
        ),
        (
            "fastswap",
            TxMetrics {
                quorum_votes: 10,
                ..metrics(FastSwapSettlement, 183_049)
            },
        ),
        (
            "nav_reserve",
            TxMetrics {
                creation_reserve: 10,
                proof_count: 1,
                ..metrics(Sp1Groth16Asset, 14_801)
            },
        ),
        ("nav_mint", metrics(NavCoinMint, 11_465)),
        (
            "orchard_native",
            TxMetrics {
                proof_count: 1,
                orchard_action_count: 2,
                ..metrics(OrchardNative, 18_929)
            },
        ),
        (
            "asset_orchard_swap",
            TxMetrics {
                proof_count: 1,
                ..metrics(AssetOrchardSwap, 20_999)
            },
        ),
        (
            "asset_orchard_egress",
            TxMetrics {
                proof_count: 1,
                ..metrics(AssetOrchardPrivateEgress, 16_488)
            },
        ),
        (
            "nft_mint",
            TxMetrics {
                creation_reserve: 10,
                ..metrics(NftMint, 11_264)
            },
        ),
        ("nft_offer", metrics(NftOfferAccept, 11_205)),
        (
            "governance_quorum",
            TxMetrics {
                amendment_count: 1,
                ..metrics(GovernanceQuorumBatch, 22_538)
            },
        ),
        (
            "fastswap_two_quorums",
            TxMetrics {
                quorum_votes: 10,
                ..metrics(FastSwapSettlement, 183_355)
            },
        ),
        (
            "fastpay_cert_quorum_17",
            TxMetrics {
                quorum_votes: 17,
                fastpay_pruning_active: true,
                payload_bytes: 178_635,
                ..cert
            },
        ),
        (
            "fastpay_unwrap_quorum_17",
            TxMetrics {
                quorum_votes: 17,
                fastpay_pruning_active: true,
                payload_bytes: 173_498,
                ..unwrap
            },
        ),
        (
            "fastpay_eight_outputs",
            TxMetrics {
                fastpay_pruning_active: true,
                payload_bytes: 76_238,
                output_count: 8,
                ..cert
            },
        ),
        (
            "everyday_signed_payment",
            TxMetrics {
                sig_scheme: SigScheme::MlDsa87,
                creates_new_account: true,
                creation_reserve: 10,
                ..metrics(TransparentTransfer, 15_376)
            },
        ),
    ];
    let proof = tx_proof_units_v1(&metrics(Sp1Groth16Asset, 0)).unwrap();
    let limit = postfiat_types::FEE_V1_BLOCK_PROOF_COMPUTE_UNITS_MAX;
    assert_eq!((proof, limit / proof), (1_000, 4));
    let dir = tempfile::tempdir().unwrap();
    let trace = dir.path().join("rust.trace");
    let mut rows = String::new();
    let mut labels = std::collections::BTreeSet::new();
    for (label, m) in vectors {
        assert!(labels.insert(label));
        let fee = minimum_fee_v1(&m).unwrap();
        let units = tx_proof_units_v1(&m).unwrap();
        rows.push_str(&format!("{label}\t{fee}\t{units}\n"));
    }
    assert_eq!(labels.len(), 23);
    // The spec states how many vectors this test compares. Every count it
    // states must match the vector list above, so a new vector cannot leave
    // the spec stale.
    let spec_path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/specs/fee-schedule-v1.md");
    let spec = fs::read_to_string(&spec_path).unwrap();
    let stated = stated_vector_counts(&spec);
    assert!(
        !stated.is_empty(),
        "no vector count found in {}",
        spec_path.display()
    );
    let stale: Vec<_> = stated
        .iter()
        .filter(|&&(_, count)| count != labels.len())
        .collect();
    assert!(
        stale.is_empty(),
        "docs/specs/fee-schedule-v1.md states a vector count other than {} at (line, count): {:?}",
        labels.len(),
        stale
    );
    fs::write(&trace, &rows).unwrap();
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../formal/lean/fee-schedule-v1");
    let executable = "fee_schedule_v1_check";
    let build = Command::new("lake")
        .current_dir(&model)
        .args(["build", "--wfail", executable])
        .output()
        .unwrap();
    assert!(
        build.status.success(),
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let check = || {
        Command::new(model.join(".lake/build/bin").join(executable))
            .arg("--trace")
            .arg(&trace)
            .output()
            .unwrap()
    };
    let result = check();
    assert!(
        result.status.success(),
        "{}\n{rows}",
        String::from_utf8_lossy(&result.stderr)
    );
    for mutated in [
        rows.replace("fastlane_dual\t348", "fastlane_dual\t347"),
        rows.replace("nav_reserve\t35059", "nav_reserve\t35058"),
        rows.replace("fastpay_cert_pruned\t221", "fastpay_cert_pruned\t191"),
        rows.replace("fastswap\t1055", "fastswap\t1000"),
        rows.replace("orchard_native\t14053\t325", "orchard_native\t14053\t324"),
        rows.replace(
            "asset_orchard_swap\t42058\t1050",
            "asset_orchard_swap\t42058\t1000",
        ),
    ] {
        assert_ne!(mutated, rows);
        fs::write(&trace, mutated).unwrap();
        assert_eq!(check().status.code(), Some(1));
    }
    println!("fee-schedule-v1 differential oracle passed (23 vectors)");
}

/// Every (line, count) where the spec states how many vectors this test
/// compares: a number followed within three words by `vectors`, or followed by
/// `Rust fee and unit pairs`. Markdown emphasis and punctuation around a word
/// are not part of it, so `**18**` reads as 18 and `vectors.` as `vectors`.
fn stated_vector_counts(spec: &str) -> Vec<(usize, usize)> {
    let mut stated = Vec::new();
    for (line, text) in spec.lines().enumerate() {
        let words: Vec<&str> = text
            .split_whitespace()
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
            .collect();
        for (i, word) in words.iter().enumerate() {
            let Ok(count) = word.parse::<usize>() else {
                continue;
            };
            let next = &words[i + 1..];
            if next.iter().take(3).any(|&w| w == "vectors")
                || next.starts_with(&["Rust", "fee", "and", "unit", "pairs"])
            {
                stated.push((line + 1, count));
            }
        }
    }
    stated
}

#[test]
fn stated_vector_counts_reads_the_spec_phrasings() {
    let spec = "the 23 floor vectors, budget soundness\n\
                the 23 canonical vectors.\n\
                passes the 23 canonical floor vectors offline.\n\
                compares all 23 Rust fee and unit pairs to the Lean executable\n\
                on all 23 vectors. Check admission results";
    assert_eq!(
        stated_vector_counts(spec),
        [(1, 23), (2, 23), (3, 23), (4, 23), (5, 23)]
    );
}

#[test]
fn stated_vector_counts_reads_an_emphasised_count() {
    assert_eq!(
        stated_vector_counts("23 vectors.\n**18** vectors"),
        [(1, 23), (2, 18)]
    );
}

#[test]
fn stated_vector_counts_needs_the_whole_word_vectors() {
    assert_eq!(
        stated_vector_counts("2 vectorscope\npinned by T-6 vectors"),
        Vec::<(usize, usize)>::new()
    );
}
