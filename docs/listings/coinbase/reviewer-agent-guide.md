# Reviewing Post Fiat L1 for an exchange integration: a guide for AI agents

> **Source integration update, 2026-10-22:** this source tree incorporates
> PRs #138–#144 and #49, including the recipient/memo integration fixes.
> The network descriptions below retain the deployed October 21 baseline.
> Deployment, history-index backfill, exact archived-chain replay and governance
> activation are separate pending steps. The successor reserve identity remains
> a candidate, not a registered or live profile.


Prepared for Coinbase listing and integration reviewers, 2026-10-22.
Companion documents: the [integration plan](integration-plan.md) and the
[comparisons with XRP, Zcash and post-quantum chains](comparisons.md).

## 1. Purpose

This guide tells an AI agent how to review Post Fiat L1 (PFTL, repository
`postfiatorg/postfiatl1v2`) the way an exchange's integration and security
reviewers would. It covers:

- the rules the agent must follow;
- the order in which to read the repository, and what to extract from each
  file;
- a map of every crate;
- commands that test the claims an exchange cares about, with the results
  observed on 2026-10-22;
- a checklist that maps PFTL evidence onto Coinbase's Digital Asset Security
  Assessment Framework (DASAF);
- contradictions already found, and questions to put to the Post Fiat team.

The agent's job is to establish what is true at a pinned commit and to say
plainly what is not established. Its job is not to argue for a listing.

**Starting facts.** PFTL runs as `postfiat-wan-devnet-2`, a devnet of six
validators that the Post Fiat Foundation administers
([chain-state-current.md:571-572](../../status/chain-state-current.md);
[whitepaper.md:162](../../whitepaper.md)). The repository calls it a "closed
controlled devnet" that outsiders cannot yet join as validators
([public-operator-runbook.md:12-13](../../runbooks/public-operator-runbook.md)).
There is no mainnet. The code has not been externally audited
([SECURITY.md:27-31](../../../SECURITY.md)).

## 2. Ground rules

1. **The repository is the source of truth.** Record the commit you review
   (`git rev-parse HEAD`) at the top of your report. This guide's line
   numbers refer to `ac7a49822`, the head of `main` on the morning of 2026-10-22. The five later commits on `main` (through `a2516a1b8`) change storage-evidence tooling, plans and handoffs only, not `crates/`, `third_party/` or Cargo files, so code line references still hold. If your commit differs,
   re-locate each reference with `grep -n` before you cite it.
2. **Cite `file:line` for every claim.** Use paths relative to the
   repository root. For a range, cite the first and last line. A claim with
   no citation is an opinion and must be labelled as one.
3. **Prefer code over documents.** When a document and the code disagree,
   report the disagreement with both locations, state what the code does, and
   say which document is stale. Section 7 lists disagreements already found.
4. **Keep four kinds of status apart:**
   - *in source*: a commit exists;
   - *deployed*: the commit is an ancestor of the release recorded in
     [chain-state-current.md](../../status/chain-state-current.md);
   - *activated*: a consensus rule is live at a recorded height;
   - *demonstrated*: a retained, project-authored record exists. The
     whitepaper says "neither word means independently audited"
     ([whitepaper.md:17](../../whitepaper.md)).

   To test whether a fix is deployed, run
   `git merge-base --is-ancestor <fix-commit> <release-source-commit>`.
5. **Project-authored evidence is not independent evidence.** Reports under
   `reports/`, `benchmarks/` and `deployments/` were produced by the project.
   Describe them as such.
6. **Point-in-time state is not current state.** `chain-state-current.md` is
   a log of observations with timestamps. Quote the timestamp. A current Git
   HEAD is not deployment evidence ([cobalt.md:48-49](../../governance/cobalt.md)).
7. **Do not touch live systems or keys.** Use read-only RPC only. Do not
   submit transactions, request faucet funds or handle key files. Do not
   commit, push or edit repository files.
8. **Keep the worktree clean.** Set `CARGO_TARGET_DIR` outside the
   repository. Do not run anything that writes `Cargo.lock` files into
   excluded workspaces (`third_party/*`, `tools/*`, `programs/*`). Copy them
   to a temporary directory first.
9. **Keep test scope proportional.** Orchard and Asset-Orchard proving tests
   are release-scale (minutes each). Run them only when the claim needs them
   ([AGENTS.md, "Keep test scope proportional"](../../../AGENTS.md)).
10. **Cite external facts with URLs.** Mark anything you could not confirm.
    Several Coinbase and EUR-Lex pages block automated fetches; say so rather
    than guess.

## 3. Reading order

Read in this order. Each entry says what to extract and what to watch for.

| # | File | Extract | Watch for |
|---|---|---|---|
| 1 | [whitepaper.md](../../whitepaper.md) | Part 1 mechanisms (§1.1–1.11); Part 3 claim table (`:296-321`); the honesty conventions at `:17` | Pinned to commit `aa8b365f` (2026-09-07). The consensus caveat at `:197` and `:317` is stale (section 7, C1). |
| 2 | [architecture/overview.md](../../architecture/overview.md) | Four protocol planes; crate roles and dependency graph | The crate table lists 9 of 28 crates; use section 4 below. |
| 3 | [architecture/finality.md](../../architecture/finality.md) and [consensus-signing-rounds.md](../../architecture/consensus-signing-rounds.md) | `f` and `q` (`:9-10`); prepare/precommit/commit rule (`:14-19`); timeout certificates (`:44-52`); shared round floor (`:54-58`); client rule: certificate **and** accepted receipt (`:94-99`) | The legacy direct-certificate mode below `consensus_v2_activation_height`. The devnet activates v2 at height 1 ([genesis fixture](../../../crates/node/testdata/pfeth-reserve-replay/genesis.json)). |
| 4 | [governance/cobalt.md](../../governance/cobalt.md), then [cobalt-adversarial-verification-results.md](../../governance/cobalt-adversarial-verification-results.md) | Cobalt's scope (validator trust only); activation at 916; rotations at 917 and 924; rollback and return at 922/923 | The doc's own boundary: "operator decentralization is not claimed" ([cobalt.md:136-137](../../governance/cobalt.md)). The E6 independent-operator gate is open ([whitepaper.md:316](../../whitepaper.md)). |
| 5 | [architecture/settlement-lanes.md](../../architecture/settlement-lanes.md) | The five lanes and each one's terminal proof | FastPay and FastSwap finality is *not* block finality. A custodian must know which lanes can credit its addresses. |
| 6 | [specs/transparent-transaction-envelope.md](../../specs/transparent-transaction-envelope.md) | v1 signing bytes, `tx_id` rule, replay checks, canonical fixture | Its code references are stale (C5). `payment_v2` (with memos) is defined only in code: [transactions_mempool_receipts.rs:79-254](../../../crates/types/src/transactions_mempool_receipts.rs). |
| 7 | Addresses and keys: [crypto_provider/src/lib.rs:13-232](../../../crates/crypto_provider/src/lib.rs); [rpc_sdk/src/wallet_sdk.rs:1078-1107](../../../crates/rpc_sdk/src/wallet_sdk.rs); [specs/account-key-rotation-boundary.md](../../specs/account-key-rotation-boundary.md) | Address = `pf` + hex(SHA3-384(domain ‖ 0 ‖ pk)[..20]), no checksum; seed derivation includes chain ID; key bound at first spend; no account rotation | The address format appears only in the wallet specs ([chrome-wallet.md:33-34](../../specs/chrome-wallet.md); [web-wallet.md:57-58](../../specs/web-wallet.md)), not in a protocol spec. The protocol does not validate recipient format for transfers and `payment_v2` ([transactions_mempool_receipts.rs:162](../../../crates/types/src/transactions_mempool_receipts.rs); [entrypoints.rs:675](../../../crates/execution/src/entrypoints.rs)). |
| 8 | [rpc/overview.md](../../rpc/overview.md), [rpc/methods.md](../../rpc/methods.md), [rpc/account-history.md](../../rpc/account-history.md), [runbooks/rpc-method-inventory.md](../../runbooks/rpc-method-inventory.md) | Read methods (`status`, `tx`, `blocks`, `receipts`, `account`, `account_tx`); controlled write methods; `truncated` semantics | `account_tx` lists transparent row kinds only. Check which lanes can credit an address without an `account_tx` row. |
| 9 | [specs/wallet-exchange-custody-model.md](../../specs/wallet-exchange-custody-model.md), [wallets/custody-and-exchange.md](../../wallets/custody-and-exchange.md) | Per-customer deposit addresses; no BIP32 or xpub; withdrawal flow; watch-only limits; remaining production work | Dated 2026-05-21; predates `payment_v2` and the account-history index (C3). |
| 10 | [privacy/overview.md](../../privacy/overview.md), [privacy/deposit-spend-withdraw.md](../../privacy/deposit-spend-withdraw.md), [privacy/disclosure.md](../../privacy/disclosure.md), [security/halo2-dependency.md](../../security/halo2-dependency.md) | Upstream Orchard/Halo2 use; turnstile; public versus hidden fields; disclosure packet contents; view-key export | Turnstile failure behaviour differs between documents (C4). |
| 11 | [navcoins/index.md](../../navcoins/index.md), [tools/nav-reserve-proof/README.md](../../../tools/nav-reserve-proof/README.md), [review/nav-reserve-proof-mechanics-review-20260924.md](../../review/nav-reserve-proof-mechanics-review-20260924.md), [review/nav-reserve-proof-successor-proposal-20260924.md](../../review/nav-reserve-proof-successor-proposal-20260924.md) | NAV invariant; 584-byte public values; verifier kinds; findings G1, N1, A1; PR #49 | A666 still uses the legacy `sp1-groth16` path, which binds no genesis, asset or epoch. |
| 12 | [quantum/authorization.md](../../quantum/authorization.md), [quantum/signature-size-and-certificates.md](../../quantum/signature-size-and-certificates.md) | What ML-DSA-65 covers | The SLH-DSA recovery diagram describes something that does not exist (C2). |
| 13 | [SECURITY.md](../../../SECURITY.md) | Intake channel (`:5-11`); 72-hour acknowledgement (`:18-20`); only latest `main` supported (`:22-25`); threat model (`:33-40`); limitations (`:49-69`) | Validator keys are plaintext files; there is no HSM path. |
| 14 | [status/release-gate-inventory.md](../../status/release-gate-inventory.md) | 21 gates: 4 DONE, 16 OPEN, 1 UNKNOWN (`:42`) | Rows 3, 11–15, 17–21 are the exchange-relevant open items. |
| 15 | [review/defect-inventory-20260910.md](../../review/defect-inventory-20260910.md) | 142 rows: 27 P1, 77 P2, 38 P3 (`:4`); status of each P1 | "Not deployed" notes are stale for several fixes (C8). |
| 16 | [status/chain-state-current.md](../../status/chain-state-current.md) | Deployed release, source commit, executable hash, height, roots, observation times | Entries are newest first; each is a point-in-time observation. |

Also read the [postmortems](../../postmortems/devnet-registry-continuation-wedge-2026-08-31.md)
(the directory holds five) and the
[FastPay effect-anchoring fix](../../status/fastpay-effect-anchoring-fix-20260928.md)
for liveness history, and
[OPEN-SOURCE-CRYPTOGRAPHY-INVENTORY-20260716.md](../../status/OPEN-SOURCE-CRYPTOGRAPHY-INVENTORY-20260716.md)
for the cryptographic boundary.

## 4. Crate map

The root [Cargo.toml](../../../Cargo.toml) lists 28 workspace members. Two
more directories under `crates/` are Foundry (Solidity) packages, not Rust
crates. `programs/*`, `tools/*` and `third_party/fips204` are excluded from
the workspace. `third_party/halo2_proofs` replaces crates.io `halo2_proofs`
through `[patch.crates-io]`.

| Directory | Package | What it is | Notable targets |
|---|---|---|---|
| `arc-conformance` | `arc-conformance` | Golden-fixture checks for the Arc testnet (chain 5,042,002): Ed25519 commit certificates, validator registry, receipt-trie proofs. Its `address_from_public_key` derives EVM addresses, not PFTL addresses. | bins `capture`, `capture_receipts` |
| `arc-sp1-contracts` | — (Foundry) | Pins the SP1 v6.1.0 Groth16 verifier and gateway for Arc (solc 0.8.20). | `test/`, `script/` |
| `bench_harness` | `postfiat-bench` | Internal benchmark and acceptance harness: ML-DSA signing, ordering, execution, storage, bridge. | `postfiat-bench`, `postfiat-storage-corpus-batches` |
| `bridge` | `postfiat-bridge` | Bridge state machine, witness attestations, Ethereum receipt and checkpoint verification. | — |
| `cobalt_adversarial_oracle` | `postfiat-cobalt-adversarial-oracle` | Second, independent Cobalt E1 oracle and corpus generator; depends on no PFTL crate. | bin of the same name |
| `cobalt_decision_oracle` | `postfiat-cobalt-decision-oracle` | Independent oracle for Cobalt activation and retirement decisions. | bin of the same name |
| `cobalt_e1_harness` | `postfiat-cobalt-e1-harness` | Cross-checks both oracles against production Cobalt. | bin |
| `cobalt_e2_harness` | `postfiat-cobalt-e2-harness` | Byzantine-validator campaign (E2). | bin |
| `cobalt_e3_harness` | `postfiat-cobalt-e3-harness` | Adversarial durable-recovery campaign (E3). | bin |
| `consensus_cobalt` | `postfiat-consensus-cobalt` | Cobalt: essential subsets, trust graphs, RBC/ABBA/MVBA, DABC ratification, validator-admission policy, cover extractor. | 4 examples (one needs `cobalt-unsafe-simulation`) |
| `crypto_provider` | `postfiat-crypto-provider` | ML-DSA-65 wrappers over vendored `fips204`; signing contexts; SHA3-384 domain hashing; address derivation. | features `mldsa-guest-acceleration`, `sp1-cycle-tracking` |
| `ethereum-contracts` | — (Foundry) | Solidity 0.8.24 contracts: bridge vaults, PFTL finality and withdrawal verifiers, Uniswap primary market, mint controller, NAV guard. | 21 test files |
| `execution` | `postfiat-execution` | Deterministic state transition and receipts: fees, reserve, transfers, `payment_v2`, issued assets, NAV, SP1 Groth16 verification. | — |
| `fastpay-prototype` | `postfiat-fastpay-prototype` | Research prototype of FastPay owned-object payments with 2f+1 certificates. | `fastpay-m1-bench`, `fastpay-flow` |
| `fastswap_model` | `postfiat-fastswap-model` | Explicit-state safety model of FastSwap v1. | `fastswap-model-check` |
| `fuzz_harness` | `postfiat-fuzz` | Adversarial and fuzz targets, including `native-supply-invariants`. | `postfiat-fuzz` |
| `mempool_dag` | `postfiat-mempool-dag` | DAG batch dissemination and payload availability (1 MiB / 1,024 transactions per batch). | — |
| `nav_reserve_protocol` | `postfiat-nav-reserve-protocol` | Host-side construction of NAV reserve packets and composite source roots. | — |
| `network` | `postfiat-network` | Bounded validator networking, message framing, fault plans. | — |
| `node` | `postfiat-node` | Validator node, RPC server, CLI, wallet flows, Orchard actions, Cobalt handoff, storage commit. | bins `postfiat-node` ([Cargo.toml:13-15](../../../crates/node/Cargo.toml)), `asset-orchard-local-service`, six `postfiat-cobalt-*` tools, `pftl_swapd`, `pftl_swapctl` and others; integration tests `atomic_swap_local_six`, `fastpay_default_rpc`, `fastswap_local_six`, `wallet_test_vector_redaction` |
| `ordering_fast` | `postfiat-ordering-fast` | Quorum arithmetic, QC/TC primitives, Consensus v2 signer safety and certificates. | — |
| `pftl_uniswap_proofs` | `postfiat-pftl-uniswap-proofs` | Proof statement for finalized PFTL-to-Uniswap primary-mint receipts. | — |
| `pfusdc_proofs` | `postfiat-pfusdc-proofs` | Tier-4 pfUSDC proof-statement verification. | — |
| `privacy` | `postfiat-privacy` | Debug shielded-value semantics and the boundary to the proof adapter. | — |
| `privacy_orchard` | `postfiat-privacy-orchard` | Orchard/Halo2 adapter and the Asset-Orchard circuits, notes, note encryption and pinned keys. | — |
| `proofs` | `postfiat-proofs` | Proof interfaces and verification policies; debug proof system flagged in the cryptography inventory. | — |
| `rpc_sdk` | `postfiat-rpc-sdk` | Client RPC, response validation, wallet SDK (backup, identity, quote-bound signing). | `postfiat-rpc-sdk`, FastSwap tools; 11 integration tests |
| `storage` | `postfiat-storage` | Persistence and replay storage (redb, keyed integrity). | `transactional_crash_fixture` |
| `types` | `postfiat-types` | Canonical protocol types, constants, signing bytes, genesis. | examples `pftl_uniswap_packet_digest`, `pftl_uniswap_receipt_proof` |
| `wallet_wasm` | `postfiat-wallet-wasm` | Browser WASM wallet core: key generation, signing, address derivation. | cdylib + rlib |

Outside `crates/`, the reviewer will also meet:
- `tools/nav-reserve-proof`, the reserve-proof kit;
- `programs/pfusdc-*` and `programs/pftl-uniswap-receipt`, the SP1 guests;
- `python/postfiat_rpc`, the Python RPC client and operator CLIs;
- `wallet-web` and `wallet-extension`, the wallets.

## 5. How to verify the key claims

**Setup.** The toolchain is pinned to Rust 1.95.0
([rust-toolchain.toml](../../../rust-toolchain.toml)). Run from the
repository root:

```bash
export CARGO_TARGET_DIR=/tmp/pftl-review-target   # keep target/ out of the worktree
git rev-parse HEAD
```

The results below were observed on 2026-10-22 at `ac7a49822` on a 32-core
host with a warm Cargo registry. A cold build takes longer. Every test listed
passed.

### 5.1 Signatures, addresses and the transaction envelope

| Claim | Command | Observed result | Code |
|---|---|---|---|
| ML-DSA-65 signing and verification, context separation, seeded keygen, differential test against crates.io `fips204` 0.4.6 | `cargo test --locked -p postfiat-crypto-provider --lib` | 5 passed (about 11 s) | [crypto_provider/src/lib.rs:311-599](../../../crates/crypto_provider/src/lib.rs) |
| The same tests through the accelerated (vendored, guest) path | `cargo test --locked -p postfiat-crypto-provider --features mldsa-guest-acceleration --lib` | 6 passed (adds `prepared_key_cache_has_deterministic_fifo_capacity`) | same |
| The vendored `fips204` passes NIST ACVP keyGen, sigGen and sigVer vectors | `cp -r third_party/fips204 /tmp/fips204 && cd /tmp/fips204 && CARGO_TARGET_DIR=/tmp/fips204-target cargo test --release --test integration` (copy first: the crate has no lock file and is outside the workspace) | 5 passed, 1 ignored | [third_party/fips204/tests/nist_vectors](../../../third_party/fips204/tests/nist_vectors) |
| Address derivation and the canonical envelope vector: `from = pf857c81edb95af1d64262ed6c0fdcf3ef7aff56fe`, fee 32, fixed signing hash and `tx_id` | `cargo test --locked -p postfiat-node --lib wallet_test_vector_is_deterministic_and_redacted` | 1 passed | [tests/helpers_orchard_transfer_escrow.rs:5073](../../../crates/node/src/tests/helpers_orchard_transfer_escrow.rs); expected values in the [envelope spec](../../specs/transparent-transaction-envelope.md) |
| v1 and `payment_v2` signing bytes are canonical; memo limits (4 memos, 64/64/256 bytes, 512 total) are enforced | `cargo test --locked -p postfiat-types --lib payment_v2` and `... legacy_transfer_signing_bytes_are_unchanged` | 6 passed; full types suite 151 passed | [types/src/tests.rs:1105-1230](../../../crates/types/src/tests.rs); limits at [core_chain.rs:265-269](../../../crates/types/src/core_chain.rs) |
| A memo survives mempool, batch, finality and `account_tx` | `cargo test --locked -p postfiat-node --lib payment_v2_memo_flows_through_mempool_batch_finality_and_account_tx` | 1 passed | [helpers_orchard_transfer_escrow.rs:5375](../../../crates/node/src/tests/helpers_orchard_transfer_escrow.rs) |
| How far the vendored `fips204` departs from the crates.io release | `diff -ruwB ~/.cargo/registry/src/*/fips204-0.4.6/src third_party/fips204/src` (after any build has fetched the crates.io copy) | 10 files differ, about 200 non-whitespace lines; new `cycle_tracking.rs` | [Cargo.toml:50](../../../Cargo.toml); commit `c179968a1` |

**Gaps to report.** No test sends a `payment_v2` to a malformed recipient.
Write a scratch test, outside the repository, that does so; reading
[entrypoints.rs:433-685](../../../crates/execution/src/entrypoints.rs)
predicts it will be accepted. No positive test sits exactly at 4 memos and
512 bytes. No direct `wrong_chain` test exists for transfers or `payment_v2`;
NFTs and atomic swaps have one.

### 5.2 Fees, reserve and supply

| Claim | Command | Observed result | Code |
|---|---|---|---|
| Fee = `max(1, ceil(bytes/512))` atoms, plus 10 for a new account; fee burned; 10-atom reserve on sender and recipient; zero fee rejected | `cargo test --locked -p postfiat-execution --lib transfer_` | 43 passed | [entrypoints.rs:136-151](../../../crates/execution/src/entrypoints.rs); [fees_offer_planning.rs:1-65](../../../crates/execution/src/fees_offer_planning.rs); tests `transfer_rejects_sender_or_recipient_below_reserve`, `transfer_charges_state_expansion_fee_only_for_new_recipient_accounts` |
| `payment_v2` fee counts memo bytes; `tx_id` is domain-separated from v1 | `cargo test --locked -p postfiat-execution --lib payment_v2` | 3 passed | [bridge_governance_execution_tests.rs:1813, 1857](../../../crates/execution/src/bridge_governance_execution_tests.rs) |
| Rejected transactions are charged nothing | Read `Receipt::rejected` | `fee_charged: 0`, `fee_burned: 0` | [transactions_mempool_receipts.rs:5727](../../../crates/types/src/transactions_mempool_receipts.rs) |
| Genesis supply is fixed and validated | `cargo test --locked -p postfiat-types --lib genesis` | 11 passed | [core_chain.rs:10, 374](../../../crates/types/src/core_chain.rs) |
| Every custody lane is counted once; a genesis-supply rewrite is rejected on replay | `cargo test --locked -p postfiat-node --lib native_supply` | 2 passed | [block_replay_wallet.rs:2664, 2841](../../../crates/node/src/block_replay_wallet.rs) |
| Fuzzed supply invariants | `cargo run --locked -p postfiat-fuzz -- native-supply-invariants --iterations 1000` | Not run for this guide | [fuzz_harness/src/main.rs:175](../../../crates/fuzz_harness/src/main.rs) |

### 5.3 Finality and consensus

| Claim | Command | Observed result | Code |
|---|---|---|---|
| `q = floor(2n/3)+1` and `f = floor((n-1)/3)` for n = 1..64; QC and TC acceptance and rejection; Consensus v2 signer safety, including the cross-phase round floor | `cargo test --locked -p postfiat-ordering-fast --lib` | 35 passed | [ordering_fast/src/lib.rs:338-353](../../../crates/ordering_fast/src/lib.rs); [consensus_v2.rs:1105](../../../crates/ordering_fast/src/consensus_v2.rs); [round_monotonicity.rs](../../../crates/ordering_fast/src/consensus_v2/tests/round_monotonicity.rs) |
| Node-level v2 finality: four nodes need both QCs for the exact block; a delayed precommit is refused after a newer prepare; the floor survives snapshot restore | `cargo test --locked -p postfiat-node --lib consensus_v2` | 9 passed | [consensus_v2_finality.rs:458](../../../crates/node/src/consensus_v2_finality.rs); [consensus_v2_delayed_certificate_tests.rs](../../../crates/node/src/consensus_v2_delayed_certificate_tests.rs) |
| The documented regression suite | `cargo test -p postfiat-ordering-fast -p postfiat-node --lib consensus_v2 --locked` | As above | [consensus-signing-rounds.md:90-91](../../architecture/consensus-signing-rounds.md) |

### 5.4 Cobalt

| Claim | Command | Observed result | Code |
|---|---|---|---|
| Ratification needs full essential-subset support; insufficient support and tampering are rejected; essential-subset arithmetic matches the Cobalt paper | `cargo test --locked -p postfiat-consensus-cobalt --lib` | 75 passed (about 3 s) | [consensus_cobalt/src/tests.rs:1069, 3033, 3320, 3520](../../../crates/consensus_cobalt/src/tests.rs) |
| Handoff consumer: current-registry authorizations bound to payload, parent lock, sequence, slot and expiry | `cargo test --locked -p postfiat-node --lib cobalt_handoff` | Not run for this guide | [cobalt_handoff.rs:1000+](../../../crates/node/src/cobalt_handoff.rs) |
| Retained adversarial evidence | `PYTHONPATH=python python3 -m postfiat_rpc.cobalt readiness` | Not run for this guide | [cobalt.md:51-61](../../governance/cobalt.md) |

### 5.5 Privacy and the Orchard advisory

| Claim | Command | Observed result | Code |
|---|---|---|---|
| The vendored `halo2_proofs` equals upstream commit `f6200ada…` plus the documented 361-line patch | `LC_ALL=C scripts/verify-vendored-halo2` (needs network) | Passes with `LC_ALL=C`. **Fails** under `en_US.UTF-8`: the expected and actual file inventories hold the same entries, but `sort` orders them differently under that locale | [scripts/verify-vendored-halo2](../../../scripts/verify-vendored-halo2); [halo2-dependency.md](../../security/halo2-dependency.md) |
| Current Asset-Orchard swap and private-egress verifying keys match the circuit as built today (`halo2_gadgets` 0.5.0, `CircuitVersion::AnchoredBase`) | `cargo test --release --locked -p postfiat-privacy-orchard --lib full_shape_key_metadata_is_pinned_and_consistent -- --ignored --test-threads=1` | 2 passed in 345 s | [asset_orchard_circuit_tests.rs:1944, 2442](../../../crates/privacy_orchard/src/asset_orchard_circuit_tests.rs); pins at [asset_orchard_circuit.rs:116-123, 188-195](../../../crates/privacy_orchard/src/asset_orchard_circuit.rs) |
| No code selects the vulnerable gadget variant | `grep -rn "InsecureUnanchoredBase\|CircuitVersion::" crates/` | Five `AnchoredBase` sites; no `InsecureUnanchoredBase` | [asset_orchard_circuit.rs:837, 1473, 1949](../../../crates/privacy_orchard/src/asset_orchard_circuit.rs); [asset_orchard_sinsemilla.rs:674, 719](../../../crates/privacy_orchard/src/asset_orchard_sinsemilla.rs) |
| Upstream Orchard uses the fixed circuit | Read [verify.rs:1883](../../../crates/privacy_orchard/src/verify.rs) and `orchard-0.14.0/src/circuit.rs:844-847` in `~/.cargo/registry/src` | `VerifyingKey::build()` builds `FixedPostNu6_2` | [Cargo.lock:2578-2579](../../../Cargo.lock) |

### 5.6 NAV reserve proofs

| Claim | Command | Observed result | Code |
|---|---|---|---|
| The SP1 Groth16 verifier accepts a real proof and rejects a tampered proof, a wrong vkey, a policy mismatch and a net-assets mismatch | `cargo test --locked -p postfiat-execution --lib nav_sp1` | 7 passed (about 27 s) | [nav_sp1_verifier.rs:547-670](../../../crates/execution/src/nav_sp1_verifier.rs) |
| `sp1-nav-reserve-v1` binds genesis, asset, profile, epoch, time, roots and totals, and rejects substitution and replay | `cargo test --locked -p postfiat-execution --lib nav_reserve` | 4 passed | [nav_sp1_verifier.rs:216, 801-1030](../../../crates/execution/src/nav_sp1_verifier.rs) |
| The legacy `sp1-groth16` path reads only totals and the policy hash (finding G1) | Read `verify_sp1_groth16_with_options` and `decode_aggregate_v2_totals` | Confirmed by reading | [nav_sp1_verifier.rs:344-432](../../../crates/execution/src/nav_sp1_verifier.rs) |
| Status of the successor fixes | `gh pr view 49 -R postfiatorg/postfiatl1v2 --json state,mergedAt` | included in source; verify live PR state with this command | [PR #49](https://github.com/postfiatorg/postfiatl1v2/pull/49) |

### 5.7 Whole-workspace and deployment checks

- **CI battery.** `cargo test --workspace --locked`
  ([.github/workflows/rust-ci.yml:47-52](../../../.github/workflows/rust-ci.yml)).
  Long; run it once, last. For this guide the full lib suites of
  `postfiat-types` (151 tests), `postfiat-execution` (216),
  `postfiat-ordering-fast` (35), `postfiat-consensus-cobalt` (75) and
  `postfiat-rpc-sdk` (191) passed. The full `postfiat-node` lib suite (434
  tests) had not finished after 13 minutes in a debug build and was stopped;
  only the filtered node tests listed above were run to completion.
- **Deployed fixes.** For each fix you rely on, run
  `git merge-base --is-ancestor <fix> 86706699`. `86706699` is the source of
  release `store-handle-20261021`, deployed to all six validators on
  2026-10-21 ([chain-state-current.md:3-20](../../status/chain-state-current.md)).
  `e95efbdf`, `c9a61fcd`, `f2dea308`, `f9f13ead`, `8644f0af` and `15af691d`
  all pass this check.
- **Following the chain** (needs RPC access from the team):
  `postfiat-node rpc-catch-up-certified-delta --expected-height N
  --expected-block-hash H --expected-state-root R`, then compare `status`
  across endpoints
  ([public-operator-runbook.md:175-211](../../runbooks/public-operator-runbook.md)).

## 6. Checklist against Coinbase's assessment framework

Coinbase's Digital Asset Security Assessment Framework has five review
categories:

- **Vulnerabilities:** "Known vulnerabilities have been remediated."
- **Transaction Finality & Balance Certainty:** "The ability to determine
  when transactions are effectively finalized."
- **Trustless Node Operation:** "Open access to independently verify the
  legitimacy of network operations."
- **Coinbase Compatibility:** "The asset's compatibility with Coinbase
  systems."
- **Support:** "Sufficient support from the asset issuer available."

A critical risk fails a review on its own. Coinbase's worked example is a
"central authority" that can "arbitrarily control block production"
([Coinbase, 2022-11-29](https://www.coinbase.com/blog/reviewing-blockchain-designs-to-determine-confidence-in-custodiability)).

### 6.1 Vulnerabilities

| Check | PFTL evidence | Known gaps |
|---|---|---|
| External audit | None ([SECURITY.md:27-31](../../../SECURITY.md)) | Specialist reviews of consensus, circuits, contracts and bridge are open ([release gates](../../status/release-gate-inventory.md) rows 11–14). |
| Internal defect tracking | [Defect inventory](../../review/defect-inventory-20260910.md): 142 rows. By its status column, 20 of 27 P1 rows are fixed or closed. | Open or only dispositioned P1 rows include SH-03 (wallet keys or note openings copied to validators; cleanup not guaranteed on SIGKILL or compromise) and SH-10 (release-ID reuse before aggregate verification). Recount: the parse is approximate. |
| Cryptographic dependencies | [Cryptography inventory](../../status/OPEN-SOURCE-CRYPTOGRAPHY-INVENTORY-20260716.md); Orchard advisory handled ([comparisons §2.3](comparisons.md#23-the-2026-orchard-soundness-bug-and-what-it-means-for-pftl)) | Replay verifying keys of unknown provenance; Orchard 0.15 migration deadline in [deny.toml:14](../../../deny.toml) has passed. |
| Consensus safety | Cross-phase round floor in code with regressions (section 5.3) | No progress (liveness) theorem ([whitepaper.md:197](../../whitepaper.md)). |
| Reserve proofs | [Mechanics review](../../review/nav-reserve-proof-mechanics-review-20260924.md): three P1 findings | G1 unfixed for A666; PR #49 included in source, not deployed. Relevant to NAVCoins, not to native PFT custody. |
| Dependency policy | [deny.toml](../../../deny.toml); `cargo-deny` in CI ([product-security-ci.yml:64](../../../.github/workflows/product-security-ci.yml)) | Review each advisory ignore and its reason. |

### 6.2 Transaction finality and balance certainty

| Check | PFTL evidence | Known gaps |
|---|---|---|
| Deterministic finality | Commit QC from `q` distinct ML-DSA-65 precommits; no fork choice ([finality.md](../../architecture/finality.md)) | The client must also check the receipt code; certified blocks can hold rejected transactions. |
| **Central authority (critical)** | Six validators, all Foundation-administered ([whitepaper.md:162](../../whitepaper.md)); Cobalt governs validator trust only ([cobalt.md](../../governance/cobalt.md)) | **Fails today on this criterion.** E6 independent-operator gate open; release gates 18 and 20 open. |
| Who can move or burn others' funds | No native-PFT clawback or mint path ([native supply inventory](../../status/OPEN-SOURCE-NATIVE-SUPPLY-INVENTORY-20260716.md)). Issued assets support issuer-declared clawback (`asset_clawback`, [core_chain.rs:22](../../../crates/types/src/core_chain.rs)). | The Foundation "retains authority over unrelated governance scopes" ([whitepaper.md:195](../../whitepaper.md)). Enumerate every governance action (Orchard pause and resume, NAV halt, route pause, FastPay and FastSwap committee changes) and state for each whether it can freeze or move a user's native PFT. |
| History immutability | "No authority can retroactively alter certificate thresholds"; returning authority "cannot rewrite finalized history" ([whitepaper.md:195](../../whitepaper.md); [cobalt.md:24-25](../../governance/cobalt.md)) | Verify against [cobalt_handoff.rs](../../../crates/node/src/cobalt_handoff.rs). |
| Supply certainty | Genesis-only creation; per-block replay invariant (section 5.2) | Production supply and decimals not fixed in code (C7). |
| Liveness | Loss of quorum halts rather than weakening `q` | Recorded stalls: [postmortems](../../postmortems/devnet-registry-continuation-wedge-2026-08-31.md); [FastPay view-change issue](../../status/fastpay-effect-anchoring-fix-20260928.md). |

### 6.3 Trustless node operation

| Check | PFTL evidence | Known gaps |
|---|---|---|
| Open source, buildable | Public repository; pinned toolchain; `--locked` builds | Second-builder reproduction of release hashes is open (release gate 7). |
| Independent verification of history | Committed blocks embed the proposal and both QCs; full replay is "an out-of-band audit path" ([finality.md:21-24, 98-99](../../architecture/finality.md)); `rpc-catch-up-certified-delta`, `archive-window-verify` ([operator runbook](../../runbooks/public-operator-runbook.md)) | Outsiders cannot join today ([operator runbook:10-19](../../runbooks/public-operator-runbook.md)); public operator runbook gate open (row 19). Ask whether Coinbase can run a non-validating follower against the devnet. |
| History retention | Full-archive, retained and pruned roles ([state-and-storage.md](../../architecture/state-and-storage.md)) | Confirm who runs a full archive, and how a new node obtains full history. |
| RPC exposure | Public RPC only behind an authenticated TLS edge; plaintext public binds rejected ([SECURITY.md:67-68](../../../SECURITY.md)) | Write methods are "controlled" ([rpc/methods.md](../../rpc/methods.md)). |

### 6.4 Coinbase compatibility

| Check | PFTL evidence | Known gaps |
|---|---|---|
| Signing | ML-DSA-65 with FIPS 204 context `postfiat-l1-v2/tx/v1` ([crypto_provider/src/lib.rs:16](../../../crates/crypto_provider/src/lib.rs)); Mesh has an `ml_dsa_65` curve type ([PR #129](https://github.com/coinbase/mesh-specifications/pull/129)) | Coinbase custody's post-quantum signing pipeline is planned "within the next year" ([Coinbase blog](https://www.coinbase.com/blog/what-coinbase-is-doing-to-prepare-for-post-quantum-cryptography)). No HSM or external-signer interface in PFTL ([custody model](../../specs/wallet-exchange-custody-model.md)). |
| Integration API | JSON RPC and Rust/Python SDKs ([rpc_sdk](../../../crates/rpc_sdk/src/lib.rs); [python/postfiat_rpc](../../../python/postfiat_rpc/client.py)) | No Mesh implementation in the repository. |
| Address safety | Wallets check `^pf[0-9a-f]{40}$` ([popup.js:277](../../../wallet-extension/popup/popup.js)) | No checksum; protocol does not validate recipient format (section 5.1). Fix in [PR #143](https://github.com/postfiatorg/postfiatl1v2/pull/143) (included in source, deployment pending). |
| Deposit attribution | Per-customer addresses; `payment_v2` memos | No require-memo flag. `account_tx` rows carry only `memo_hash` and `memo_count` ([block_finality.rs:1009-1010](../../../crates/node/src/block_finality.rs)) and list only transparent kinds ([account-history.md](../../rpc/account-history.md)); shielded withdrawals and owned-object lanes need separate checks. Fixes in [PR #142](https://github.com/postfiatorg/postfiatl1v2/pull/142) (memo contents, shielded withdrawals) and [PR #144](https://github.com/postfiatorg/postfiatl1v2/pull/144) (require-memo flag), included in source, deployment pending. |
| Key management | Deterministic seed derivation including chain ID ([wallet_sdk.rs:1078-1107](../../../crates/rpc_sdk/src/wallet_sdk.rs)) | No BIP32 or xpub; no account key rotation; no multi-signing. |
| Transaction lifecycle | Strict next-sequence; duplicate pending sequence rejected at admission ([envelope spec](../../specs/transparent-transaction-envelope.md)) | v1 envelope has no expiry. Ask how a stuck or unwanted pending transaction is cleared. |
| Units | 1 PFT = 1,000,000 atoms in wallets ([utils.js:11-12](../../../wallet-web/src/lib/utils.js)) | Not a protocol constant. |

### 6.5 Support

| Check | PFTL evidence | Known gaps |
|---|---|---|
| Security intake | GitHub private advisory only; acknowledgement within 72 hours ([SECURITY.md:5-20](../../../SECURITY.md)) | No email or PGP fallback. Only the latest `main` is supported (`:22-25`). |
| Documentation | Extensive `docs/`, published with MkDocs ([mkdocs.yml](../../../mkdocs.yml)) | Several documents are stale (section 7). |
| Release discipline | [release-process.md](../../release-process.md); signed manifests; one-validator-at-a-time rollouts logged in [chain-state-current.md](../../status/chain-state-current.md) | Per-release gates 6–8 and 10 have no public-testnet receipt yet. |
| Incident handling | [incident-response.md](../../runbooks/incident-response.md); postmortems | No external status feed. |
| Contributor base | `git shortlog -sn --since=2026-07-17 HEAD`: 1,630 of 1,867 public commits come from one author identity | Concentration risk; public history starts on 2026-07-17 (`11839c14f`). |

## 7. Contradictions already found

Report these, and re-check them at your commit. As of 2026-10-22, [PR #140](https://github.com/postfiatorg/postfiatl1v2/pull/140)
(included in source, deployment pending) corrects C1–C6 and C8–C10. C7 waits for the production
genesis specification.

| ID | Document says | Code or other source says | Assessment |
|---|---|---|---|
| C1 | The cross-phase signing fence is an open obligation with no regression ([whitepaper.md:13, 197, 317](../../whitepaper.md)) | Enforced at [consensus_v2.rs:1105](../../../crates/ordering_fast/src/consensus_v2.rs) since `bbb291ce7` (2026-09-09), with regressions; [finality.md:54-58](../../architecture/finality.md) agrees | Whitepaper stale (pinned to `aa8b365f`, 2026-09-07). Fixed in #140 (included in source). |
| C2 | Recovery activates "precommitted SLH-DSA keys already bound at genesis" ([quantum/authorization.md:59-70](../../quantum/authorization.md)) | "No SLH-DSA recovery-key path is currently implemented" ([SECURITY.md:39](../../../SECURITY.md)); none found in code ([crypto inventory:31](../../status/OPEN-SOURCE-CRYPTOGRAPHY-INVENTORY-20260716.md)) | Diagram stale. Fixed in #140 (included in source). |
| C3 | No memo or tag field; no account-history indexer ([custody model:47-49, 76](../../specs/wallet-exchange-custody-model.md)) | `payment_v2` memos ([core_chain.rs:265-269](../../../crates/types/src/core_chain.rs)); disk-backed `account_tx` ([account-history.md](../../rpc/account-history.md)) | Custody model predates both. Fixed in #140 (included in source). |
| C4 | Turnstile "violation freezes shielded action class" ([deposit-spend-withdraw.md:62](../../privacy/deposit-spend-withdraw.md)) | "An underflow rejection pauses nothing" ([whitepaper.md:110](../../whitepaper.md)) | Ask the team; trace the code path from [shielded_batch_actions.rs:2216](../../../crates/node/src/shielded_batch_actions.rs). Fixed in #140 (included in source). |
| C5 | Code references `crates/types/src/lib.rs:852`, `crates/node/src/lib.rs:8066` and `:12308` ([envelope spec:13-26](../../specs/transparent-transaction-envelope.md)) | Types moved to [transactions_mempool_receipts.rs](../../../crates/types/src/transactions_mempool_receipts.rs); vector test at [helpers_orchard_transfer_escrow.rs:5073](../../../crates/node/src/tests/helpers_orchard_transfer_escrow.rs) | Line references stale; the bytes still match (test passes). Fixed in #140 (included in source). |
| C6 | ML-DSA uses `fips204 = 0.4.6` ([crypto inventory:16](../../status/OPEN-SOURCE-CRYPTOGRAPHY-INVENTORY-20260716.md)) | Vendored copy at `third_party/fips204`, changed in 10 source files (about 200 non-whitespace lines) for SP1-guest acceleration, mostly behind features ([Cargo.toml:50](../../../Cargo.toml); commit `c179968a1`, 2026-07-19) | Inventory predates vendoring; the diff needs review. Fixed in #140 (included in source). |
| C7 | Production supply 100 billion PFT ([postfiat.org/llms.txt](https://postfiat.org/llms.txt)) | `GENESIS_NATIVE_SUPPLY_ATOMS = 1_000_000_000`, about 1,000 PFT at wallet precision ([core_chain.rs:10](../../../crates/types/src/core_chain.rs)) | Must be reconciled for production genesis. |
| C8 | "Consensus-affecting repairs remain source-only and were not activated or deployed" ([defect inventory:45, 83, 110](../../review/defect-inventory-20260910.md)) | The fix commits checked (EXE-01..03 `e95efbdf`, COB-01..02 `c9a61fcd` and others) are ancestors of the deployed source `86706699` | Deployment notes stale; activation status needs confirmation. Fixed in #140 (included in source). |
| C9 | Orchard 0.15 migration "by 2026-08-31" ([deny.toml:14](../../../deny.toml)) | Still on 0.14.0 ([Cargo.toml:54](../../../Cargo.toml)) | Deadline passed; ask for the plan. Fixed in #140 (included in source). |
| C10 | `scripts/verify-vendored-halo2` is described as a fail-closed provenance check ([halo2-dependency.md](../../security/halo2-dependency.md)) | Fails under `en_US.UTF-8` because of locale-dependent `sort`; passes with `LC_ALL=C` | Script bug; provenance itself verified. Fixed in #140 (included in source). |
## 8. Open questions for the Post Fiat team

1. **Production genesis.** What are the total supply, decimals, chain ID and
   initial validator set, and when do independent operators join? Which
   operators, under what agreements?
2. **Governance reach.** List every governance action outside Cobalt's
   validator-trust scope. Can any of them freeze, move, burn or revert native
   PFT held by a third party?
3. **Addresses.** What is the design and timeline for a checksummed address
   and for rejecting malformed recipients at admission and in execution?
   ([PR #143](https://github.com/postfiatorg/postfiatl1v2/pull/143) is the team's proposed answer; check its activation plan.)
4. **Attribution.** Will there be a require-memo (`RequireDest`-style) flag?
   Is memo-based attribution intended for exchanges? `account_tx` returns only
   `memo_hash` and `memo_count`
   ([block_finality.rs:1009-1010](../../../crates/node/src/block_finality.rs));
   which read method returns the memo bytes? ([PR #142](https://github.com/postfiatorg/postfiatl1v2/pull/142) and [PR #144](https://github.com/postfiatorg/postfiatl1v2/pull/144) are
   the proposed answers.)
5. **History completeness.** Which lanes can credit a transparent address
   (Orchard withdrawal, FastPay unwrap, FastLane exit, atomic swap legs, NAV
   redemption settlement)? Which of them appear in `account_tx`?
6. **Node access.** Can Coinbase run a non-validating follower or archive
   node against `postfiat-wan-devnet-2` now? Which endpoints, and what
   retention?
7. **Signing.** Will the protocol accept externally generated ML-DSA-65 keys
   and signatures from an HSM that supports FIPS 204 context strings? Is an
   account key-rotation transaction planned?
8. **Pending transactions.** With no expiry in the envelope, how does a
   custodian cancel or replace a transaction that is stuck in the mempool?
9. **Audits.** What are the scope, firm and timeline for audits of
   consensus, Cobalt, the Asset-Orchard circuits (`h_action`, gate P13), the
   SP1 guests and the Ethereum contracts?
10. **Orchard history.** Which circuit versions produced the proofs that the
    replay verifying keys check? Were any pre-fix (unanchored) proofs
    accepted on the devnet? What is the Orchard 0.15 plan?
11. **Consensus.** Are the consensus-affecting fixes in the deployed release
    active? When will the whitepaper's §1.9 be updated?
12. **NAVCoins.** When will A666 move off `sp1-groth16` (G1)? When will the PR #49
    candidate be requalified and registered? (As of 2026-10-22 its approval conditions are met and its checks
    pass; it is included in source, not deployed.)
13. **Legal.** Will counsel's opinion on MiCA Article 76(3) and AMLR Article
    79 be shared ([comparisons §2.5](comparisons.md#25-eu-rules-questions-for-counsel))?

## 9. Report template

Structure the agent's output as follows.

1. **Commit reviewed** and date. **Deployed release** and source commit,
   quoted from `chain-state-current.md` with its timestamp.
2. **Summary.** One paragraph per DASAF category: pass, fail or not
   established, with the deciding evidence.
3. **Findings.** For each: ID; severity (critical or non-critical in DASAF
   terms); the claim; evidence (`file:line`, command and output); and what
   would resolve it.
4. **Contradictions.** Section 7 rows confirmed, refuted or newly found.
5. **Commands run.** Exact commands, exit status, test counts, wall time.
6. **Not verified.** Everything the agent could not check, and why.
7. **Questions for the team.**
