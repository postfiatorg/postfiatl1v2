# Wave C Batch 1 verification

Base `117110071ef4c5d02be62879de93528f64d82955`. The specifications below include the literature and standards used for each rule.

| Finding | Implementation | Regression coverage |
|---|---|---|
| [Consensus](../specs/consensus-v2.md) | #738 lone-lock recovery in `ordering_fast/src/consensus_v2.rs`. The validator loop doubles budgets without a default ceiling. Block progress is independent of Cobalt admission. `node/src/halt_rescue.rs` checks a separate council's authorization for a new network. | Restart and commit after a lone lock, timer growth through view 40 and saturation, Cobalt handoff, rescue quorum and domain checks |
| [Ordering](../specs/mempool-and-ordering-v1.md) | Bounded compact TCs require one elected QC. Historical v2 still verifies its original ancestry. `transport_runtime.rs` retains batches for local and remote Prepare votes. `validator_loop/batch_pull.rs` recovers the elected payload from QC voters. | `bounded_tc_replays_with_one_qc_and_preserves_historical_resolution`, compact relay, corrupt local copy, signed TCP pull, tampering and oversized reproposal |
| [Networking](../specs/networking-v1.md) | `network/src/lib.rs` separates membership from endpoints. `transport_session.rs` checks ML-KEM-1024 with AWS-LC randomness and secret cleanup. Separate timeout and share workers back off independently. The listener reserves independent timeout and pull slots. | Endpoint migration, full share FIFO, backoff, slot accounting, ML-KEM round trip, session identity and forged hellos |
| [Messaging](../specs/message-protocol-v1.md) | `crypto_provider/src/mlkem.rs` and the Python SDK check key widths, polynomial encodings and embedded hashes. JS and Python check registration times and epoch pins, require CEK commitments by default and bind PRIVATE v2 account and key. | Modulus, malformed keys, lifetime boundaries, key reuse, rollback, wrong recipient, C1 and real PQ interoperability |
| [Signatures](../specs/signatures-multischeme-v1.md) | `execution/src/root_accounts.rs` checks countersigned rollover and effective successor onboarding. The original address key stays fixed. `state_commitment.rs` emits the extra root field only after rotation. | SDK integration checks invalid proof, replay, revoked signer, new signer and first appointment across the retirement gap |

## Results

Schema generation, formatting, workspace test compilation and strict Lean source checks passed.
The 166 distinct Rust tests passed in the following groups.

| Test selection | Passed |
|---|---:|
| Crypto provider, mempool, network and ordering | 25 + 20 + 14 + 53 |
| Cobalt source selection, node recovery and governance, genesis vectors | 2 + 24 + 2 |
| Validator loop, six-validator stopped proposer, listener capacity | 7 + 1 + 4 |
| Session authentication and KEM round trip, wallet, root SDK, deposit | 8 + 2 + 3 + 1 |

The stopped-proposer test finalized 11 further transfers with five validators and checked for forks. The release-only 10,000-request soak remained ignored. Python passed 41 tests and 20 subtests. JavaScript passed its real PQ suite. All 11 published vectors passed with a protoc round trip.

## Reproduction

Run from the repository root with the wallet proxy dependencies installed. The commands group related filters. The isolated network case is normally ignored.

```bash
export CARGO_TARGET_DIR=/tmp/cargo-wc1
python3 scripts/generate_operation_schemas.py --write
scripts/check-lean-formal-proofs --check-sources --strict-sources
cargo fmt --all -- --check
cargo check --workspace --tests
cargo test -p postfiat-network -p postfiat-mempool-dag -p postfiat-ordering-fast -p postfiat-crypto-provider --lib
cargo test -p postfiat-consensus-cobalt --lib -- coin beacon deterministic_abba_test_crs
cargo test -p postfiat-node --lib -- wc1_ lone_lock_recovers compact_timeout_relay consensus_v2_delayed_certificate_tests cobalt_handoff::tests deployed_wan_devnet_2_genesis_hash
cargo test -p postfiat-types -p postfiat-execution --lib -- genesis_hash_has_stable genesis_registry_golden
cargo test -p postfiat-node --bin postfiat-node -- wc1_ view_timeout_doubles round_deadlines_scale authenticated_health_exchange voter_refuses_oversized prune_old_vote_request_artifacts
cargo test -p postfiat-node --bin postfiat-node -- --ignored validator_loop_skips_a_dead_proposer_on_its_own_timers --test-threads=1
cargo test -p postfiat-node --bin postfiat-node -- ten_thousand_requests_return_every_slot idle_open_connections_leave_request_slots_free more_requests_at_once_than_slots_are_all_answered pass_end_answers_a_request_waiting_for_a_slot shutdown_refuses_a_request_waiting_for_a_slot --test-threads=1
cargo test -p postfiat-node --features new-devnet-accounts --bin postfiat-node -- a_v2_session_signs a_session_pins a_forged_v2 a_v2_hello directional_records wc1_fips203
cargo test -p postfiat-wallet-wasm --features new-devnet-accounts --lib -- option_d_message identity_signing
cargo test -p postfiat-rpc-sdk --features new-devnet-accounts --test root_accounts
cargo test -p postfiat-execution --features new-devnet-accounts --lib -- retirement_changes_direct_deposit_authority
PYTHONPATH=python python3 -m pytest -q python/tests/test_message_protocol*.py
node wallet-proxy/test_message_protocol.js
python3 scripts/test-message-protocol-vectors.py
```

The canonical genesis vector, registry golden vectors and deployed WAN devnet 2 genesis hash passed without changing fixtures. All 49 Lean source entries matched across six suites after refreshing the digests of eight changed Rust files. Theorem, definition, executable and allow lists are unchanged. The [account model](https://github.com/postfiatorg/postfiatl1v2/blob/ff1c7061c14e0b550fad64c29814cf410e4656ae/formal/lean/account-gov-v1/README.md) excludes the two new transitions. The source check does not extend its proof coverage.

Deployment requires coordinated protocol upgrades, a one-time change to membership-based topology files and PRIVATE v2 readers before writers. Offline rescue requires a preconfigured independent council and separately reviewed migration. The tests do not establish production availability or provider certification.
