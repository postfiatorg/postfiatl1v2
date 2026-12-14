mod lean;

#[test]
fn rust_trace_matches_lean_and_mutations_are_rejected() {
    lean::compare(
        "navcoin-vault",
        "navcoin_vault_check",
        "nav_overlay::tests::source_tests::conformance::export",
        &[
            ("|nav_reserve_double_pledge|1", "|ok|2"),
            (
                "|bind duplicate|rejected|-",
                "|bind duplicate|ok|8,100000000000,1000000000,101000000000",
            ),
            (
                "|bind tls|ok|8,100000000000,",
                "|bind tls|ok|8,101000000000,",
            ),
        ],
    );
}
