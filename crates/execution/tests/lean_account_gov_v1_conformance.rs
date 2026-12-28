mod lean;

#[test]
fn rust_trace_matches_lean_and_mutations_are_rejected() {
    lean::compare(
        "account-gov-v1",
        "account_gov_v1_check",
        "account_conformance::export",
        &[
            ("|guard 1 1 100|ok|2,2,", "|guard 1 1 100|ok|1,2,"),
            ("|edit 0 false", "|edit 0 true"),
            ("|guard_limit_exceeded|", "|ok|"),
            (
                "|deposit 10 4 true false|rejected|",
                "|deposit 10 4 true false|ok|",
            ),
            (
                "|deposit 10 4 false false|ok|2,4,",
                "|deposit 10 4 false false|ok|2,3,",
            ),
        ],
    );
}
