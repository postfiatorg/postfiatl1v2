//! Compare the PFSH03 verifier with the sampler built from Lean's proof parameters.
use pft_binius_shielded::binius_pcs::{
    eval_h_c4, DEG_BOUND, M_K_ROWS, NUM_QUERIES, N_CODE, POW_BITS, POW_MAX_ATTEMPTS,
};
use sha2::{Digest, Sha512};
use std::{path::Path, process::Command};

#[test]
fn round34_prefix_and_ordered_draws() {
    let model = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../formal/lean");
    assert!(Command::new("lake")
        .args(["build", "--wfail", "pfsh02_check"])
        .current_dir(&model)
        .status()
        .unwrap()
        .success());

    // The published winning nonce and its one-bit mutation from privacy_binius.
    let state = [0; 64];
    for (last, expected_ok) in [(0, true), (1, false)] {
        let mut nonce = [0; 48];
        nonce[..8].copy_from_slice(&701663u64.to_le_bytes());
        nonce[47] = last;
        let (ok, draws) = eval_h_c4(&state, &nonce);
        assert_eq!(ok, expected_ok);
        let bytes = (0u8..3).flat_map(|i| {
            Sha512::new()
                .chain_update([i])
                .chain_update(b"PFS-C4  ")
                .chain_update(state)
                .chain_update(nonce)
                .finalize()
        });
        let result = Command::new(model.join(".lake/build/bin/pfsh02_check"))
            .args(bytes.map(|byte| byte.to_string()))
            .output()
            .unwrap();
        assert!(result.status.success(), "{:?}", result.stderr);
        let actual: Vec<usize> = String::from_utf8(result.stdout)
            .unwrap()
            .split_whitespace()
            .map(|s| s.parse().unwrap())
            .collect();
        let mut expected = vec![
            N_CODE,
            DEG_BOUND,
            NUM_QUERIES,
            POW_BITS,
            usize::try_from(POW_MAX_ATTEMPTS).unwrap(),
            M_K_ROWS,
            N_CODE - DEG_BOUND + 1,
            usize::from(ok),
        ];
        expected.extend(draws);
        assert_eq!(actual, expected);
    }
    println!(
        "PFSH02 differential oracle passed: Round 34 parameters, prefix and {NUM_QUERIES} draws"
    );
}
