# Signature sprint before the reset

Public source baseline `bdf79d75df66c4943afe5bf71d52dcb8e1557914`. Paths and lines below refer to that commit. At this revision, `public/main` contains the call-site inventory. The normative R1–R22 text is on `superstructure/manifests`, pending integration into main. PR #480 reports a final writing score of 88.4. The milestone still calls for a named cryptography reviewer and human confirmation of the NSA source. [Specification R1–R22 and O1–O14](https://github.com/postfiatorg/postfiatl1v2/blob/1d955f9955163e145fc9f5ba7ec191b9027f58a8/docs/specs/signatures-multischeme-v1.md) · [Milestone §1](https://github.com/postfiatorg/postfiatl1v2/blob/9f48fdbc96e276c4173cbc333bba5a4caf7b3057/big_milestone/pillars/12-network-p0s.md) · [Inventory](../specs/signatures-multischeme-v1-callsites.md)

## Rule audit

Paths starting with a crate name are under `crates/`. “Legacy” means the default settings of this source revision. This audit makes no claim about running validators.

| Rule | At the pinned revision | Evidence (file:line) |
|---|---|---|
| R1 — scheme and lengths | Legacy admits only ML-DSA-65. Verification rejects keys other than 1,952 bytes and signatures other than 3,309 bytes. | `crypto_provider/src/signature.rs:313`, `crypto_provider/src/lib.rs:114` |
| R2 — signed and outer IDs | Transfer checks the signed ID against policy first, then checks the outer ID. The other account executors still compare directly with ML-DSA-65. Both rejection codes exist. | `execution/src/entrypoints.rs:295`, `:302`, `:606`, `execution/src/fee_replay_execution_tests.rs:1059` |
| R3 — v1 address | Hashes the raw key with the v1 domain and SHA3-384, truncates to 20 bytes, and checks the sender before signature verification. | `crypto_provider/src/lib.rs:229`, `execution/src/entrypoints.rs:348` |
| R4 — first-spend binding | Stores the first spending key, then enforces the stored key after address derivation. There is no scheme or fallback field. | `types/src/account_owned_asset_types.rs:8`, `execution/src/entrypoints.rs:369`, `:793` |
| R5 — purpose and chain | The transfer preimage binds transaction type, chain ID, genesis hash, version and signed scheme. The provider takes the pure-mode transaction context. | `types/src/transactions_mempool_receipts.rs:34`, `crypto_provider/src/lib.rs:28`, `execution/src/entrypoints.rs:355` |
| R6 — byte fee and caps | Transfer weight includes signed bytes, both hex fields and the outer ID. One atom per rounded-up 512 bytes plus applicable state expansion. Legacy shape validation retains the 4,096/8,192 hex caps and canonical lowercase hex. | `execution/src/fees_offer_planning.rs:9`, `:37`, `types/src/core_chain.rs:281`, `types/src/transactions_mempool_receipts.rs:66` |
| R7 — validator scheme and quorum | Registry consumers require ML-DSA-65. The existing full vote carries key and signature. Quorum is floor(2n/3)+1. A commit carries both the prepare and precommit quorum certificates. A separate compact codec has binary tags, including two reserved SLH tags. Codec availability alone does not establish validator activation. | `consensus_cobalt/src/core_types.rs:490`, `ordering_fast/src/lib.rs:345`, `ordering_fast/src/consensus_v2.rs:1280`, `types/src/consensus_v2_types.rs:154`, `types/src/compact_vote.rs:62` |
| R8 — FastPay | The owned certificate verifies the owner and votes under ML-DSA-65. The binary decoder checks lengths before verification. JSON admission checks owner auth in execution. | `execution/src/owned_transfer.rs:262`, `:348`, `node/src/fastpay_rpc_v2.rs:425`, `:561` |
| R9 — proof-guest equivalence | ML-65 dispatch retains the reference/accelerated path. The prepared-key cache has 64 entries. Differential tests exercise this property. | `crypto_provider/src/lib.rs:131`, `:145`, `:173`, `pfusdc_proofs/src/lib.rs:373` |
| R10 — role lists in signed genesis | Partial. An in-memory allowlist rejects unbuilt schemes. Genesis has no role policy for these account schemes. A locally constructed set is insufficient to activate a chain. | `crypto_provider/src/signature.rs:313`, `types/src/core_chain.rs:350` |
| R11 — ML-87 default after reset | Primitive and explicit allowlist exist. The legacy wallet and default chain still create/use ML-65. | `crypto_provider/src/signature.rs:675`, `:396`, `rpc_sdk/src/wallet_sdk.rs:1106` |
| R12 — SLH parameter set | Two 256s candidates have metadata (64-byte key, 29,792-byte signature). Neither is built into the baseline provider. | `crypto_provider/src/signature.rs:32`, `:140`, `:457` |
| R13 — envelope and exact lengths | Partial. Transfer checks both IDs and verification checks exact lengths. Transfer shape validation uses the largest key length and the largest signature length in the allowed set. Exact per-scheme lengths are checked later by the provider. Reset-specific early rejection codes and a second rotation authorization are absent. | `types/src/transactions_mempool_receipts.rs:66`, `execution/src/entrypoints.rs:295`, `crypto_provider/src/signature.rs:402` |
| R14 — v2 address | Open. V1 commits only to key bytes. Parser and checksum assume the v1 width. | `crypto_provider/src/lib.rs:229`, `crypto_provider/src/address.rs:122` |
| R15 — pure mode with context | Implemented for both ML variants in the registry. SLH lacks an implementation in the baseline. | `crypto_provider/src/signature.rs:457`, `:568`, `:641` |
| R16 — one verifier by role | Partial. PR #481 converted ordinary transfer execution and structural validation. Payment v2, other account families, rejected-fee authentication and the other inventory areas remain. | `execution/src/entrypoints.rs:226`, `:664`, `:1115`, `execution/src/rejected_fee_claim.rs:124` |
| R17 — verification fee | Size charge exists. There is no parameterized per-scheme verification charge. | `execution/src/fees_offer_planning.rs:19`, `types/src/core_chain.rs:350` |
| R18 — single-scheme validators, scheme-bound root and rotation | Proposed for ML-87. Existing registry update checks ML-65. The legacy consensus set root hashes validators and keys. Compact tags do not supply a role list or a new root. | `ordering_fast/src/consensus_v2.rs:64`, `node/src/cobalt_handoff.rs:964`, `types/src/compact_vote.rs:62` |
| R19 — pre-register fallback hash | Open. No account field or registration transaction for a hash of a future SLH key. | `types/src/account_owned_asset_types.rs:8` |
| R20 — stable address, two-authority rotation | Open. Present execution checks the address before the bound key. A rotated account needs record-first checking and old/new proof of possession over the same preimage. | `execution/src/entrypoints.rs:348`, `:369`, `types/src/account_owned_asset_types.rs:8` |
| R21 — height-based retirement | Open. No scheduled retirement, fallback reveal or freeze rule in account execution. Replay needs historical policy at the block height. | `types/src/shielded_bridge_governance.rs:2429`, `execution/src/entrypoints.rs:295` |
| R22 — legacy replay | Default list, v1 address, receipt order and account layout are preserved by the transfer slice. Its unit tests compare legacy behavior. Archived release replay is a separate check. | `execution/src/entrypoints.rs:200`, `:226`, `execution/src/fee_replay_execution_tests.rs:1043`, `types/src/account_owned_asset_types.rs:8` |

## Before the new schemes can be switched on

All four slices are required for activation on the reset chain. Compiling an experimental provider does not activate it.

| Required slice | Rules | Reset-chain design |
|---|---|---|
| BLOCKER-2 · Admission and verification cost | R4, R10, R16, R17 | Check the sender account, bound key, sequence, minimum fee and ability to pay before signature verification. Admit against a cached pending ledger. Reuse authentication for entries already admitted and invalidate pending state when its parent or policy changes. Charge the signed-policy verification fee for the selected scheme. |
| BLOCKER-3 · Rejected fees | R2, R10, R16, R17, R22 | Pass the account policy for the block height through execution and every rejected-fee claim. Carry the authentication result for the same signed bytes and signer(s) into the claim. Charge claimable, authenticated rejections once, without repeating verification. Check fee, sequence and reserve for each payer. |
| BLOCKER-4 · Lengths, addresses and account binding | R1, R4, R13, R14, R19, R20 | Resolve the signed scheme, check the matching outer ID and enforce its exact key and signature hex lengths before allocating decoded bytes. Return the specified key or signature error. Derive v2 addresses from scheme and key, and store the scheme beside the bound public key. Exercise both SLH candidates, including identical key bytes under different IDs. |
| SHOULD-FIX-6 · Envelope and transport budgets | R6, R13, R16, R17, R20, O7 | Size SDK, RPC and HTTP limits for complete signed requests, including two-owner swaps and dual-authority rotations. Alternatively specify a bounded binary or base64 encoding and price its bytes. Apply exact scheme lengths to every account envelope. Budget batch bytes and verification work together. Decide whether swaps support mixed schemes and, if so, commit each leg's scheme in the signed bytes. |

## Decision log

The founder settled the CNSA-listed signature algorithm and parameter set for the default path, ML-DSA-87 after reset, and a second family for accounts, SLH-DSA. The specification explicitly describes the remaining Part B rules as proposals. No existing-chain activation height is proposed (§7.4).

| Decision | Recommendation for approval | Blocks |
|---|---|---|
| O1/O2 — address width and hash | Adopt 32 bytes and SHA-384 for v2 addresses. I also recommend a reset-wide SHA-384 transition for IDs, roots and signed digests once cross-client genesis and replay vectors agree. Retain the specified v2 domain and separators. | Addresses, checksums, account binding, wallet/SDK and genesis vectors |
| O3/R12 — SLH family member | Select SHA2-256s for infrequent signing, subject to review and target-machine measurements. Both candidates fit the same envelope. | Canonical account scheme, key derivation and interoperability |
| R10/R11 — genesis and role defaults | Put allowed lists and defaults in one signed first-block parameters file. Offer the chosen SLH scheme for accounts from block one, remove ML-65 at reset except any approved O4 exception. Keep FastPay owners, votes, governance, observers and release keys on ML-87 initially. | Activation, node startup, offline wallet policy, role-specific call sites |
| O4 — private-payment format | Version the spend format and rebuild its proof for ML-87 before enabling it on the new chain. Require a measured proof before pricing it. | PQ payment fixed offsets, guest inputs and circuit identity |
| R13/R15/R16 — account envelope rules | Approve the signed ID, matching outer ID, exact lengths, existing contexts and pure-mode dispatch. Keep reset-only error ordering distinct from v1. | Reset validation, fee claims, wallet codecs |
| R19/R20 — fallback and rotation | Approve hash-only registration and dual authorization for rotation. Pin the fallback hash domain and canonical transaction bytes before wallet publication. Decide first-block versus post-reset rotation (spec §7.1 and milestone §1 differ). | State format, transaction types, stable-address recovery and history |
| O5/R21 — retirement authority, notice and unprepared accounts | Allow a registered validator to propose retirement and require governed validator approval. Give holders a full announced key-registration window before the effective height. Set its duration in blocks after measuring migration time. Freeze unprepared accounts pending a separately approved recovery rule. | Recovery, governance and historical replay |
| O10/R18 — non-lattice validator/governance/release path, homogeneous committees, dual votes | Keep one ML-87 signature per validator initially. Reserve scheme tags for future review. Require separate approval for committee-root/version changes, dual signatures or a different certificate quorum/layout. | Domagoj's vote, committee, transport and finality work and the corresponding proof guests |
| O12 — transport KEM | Prefer ML-KEM-1024 for new-chain validator links, subject to Domagoj validating handshake size and latency on the target transport. | Encrypted validator transport only |
| Sign-off and O6/R17 | Name an independent cryptography reviewer and confirm the NSA source. Price verification from representative validator runs and obtain governance approval for the fee table. | Launch sign-off and fee schedule |

O7/O14 cover encoding and compact votes. The [compact vote spec](../specs/consensus-compact-vote-v1.md) and codec already define the binary vote representation. Domagoj owns live wiring, registry lookup by height, quorum/root validation and replay. O7 also leaves the new account envelope's hex or binary encoding open. Retain canonical hex for v1 and agree byte-fee units before pricing any binary successor. O8 requires FastPay's frame/committee budget, O9 covers missing baseline tests, O11 covers vendoring and ACVP tests, and O13 covers the missing Lean dispatch/rotation model. These are engineering items.

## Native verification measurement

The standalone benchmark pins the crates.io `fips205` 0.5.0 release (SHA-256 `4a5a5dcc490a93ad15deabf0534af8b2b6e9d20e01e8066f6fcba4da7e316100`). Once #512 makes that source available on main, point the benchmark dependency at `../../third_party/fips205` and refresh its standalone lockfile.

Optimized Rust 1.95.0, x86-64 AMD EPYC, shared host. One synthetic 417-byte message and the account transaction context. Each row times 201 successful verifies after ten warmups on one ephemeral key/signature. Includes decoding the public key. Key generation, signing and wire decoding are outside the timed region. ML uses the baseline provider. SLH uses pure external verification in fips205 0.5.0 directly. These measurements do not establish a fee or a browser, proof-guest or node throughput budget.

| Scheme | Public key bytes | Signature bytes | Median µs | p95 µs |
|---|---:|---:|---:|---:|
| ML-DSA-65 | 1,952 | 3,309 | 157.1 | 341.4 |
| ML-DSA-87 | 2,592 | 4,627 | 255.8 | 274.3 |
| SLH-DSA-SHA2-256s | 64 | 29,792 | 714.7 | 730.2 |
| SLH-DSA-SHAKE-256s | 64 | 29,792 | 3,449.5 | 3,516.3 |

A repeat during concurrent compilation gave medians of 248.1, 420.8, 962.3 and 5,248.7 µs in table order. The signature byte counts were identical. Use dedicated validator hardware to set O6 fees.

Reproduce with `cargo run --locked --release --manifest-path benchmarks/account-signatures/Cargo.toml`.

## Ordered slices

- [x] Registry, ML-87 vectors, transfer dispatch and inventory merged in [#481](https://github.com/postfiatorg/postfiatl1v2/pull/481).
- [x] Audit the 22 rules and measure the two ML schemes and both SLH candidates.
- [x] Proposed in [#512](https://github.com/postfiatorg/postfiatl1v2/pull/512). Both SLH candidates support key generation, pure signing and verification behind an off-by-default feature. Positive and negative NIST ACVP cases cover both candidates. The default node excludes fips205.
- [x] Proposed in [#516](https://github.com/postfiatorg/postfiatl1v2/pull/516), based on #512. Both candidate transfers round-trip through JSON and execute under an explicitly supplied test policy. Default execution rejects the envelope. This test uses v1 addresses and does not activate a chain.
- [x] Proposed in [#517](https://github.com/postfiatorg/postfiatl1v2/pull/517). Payment v2, assets, both swap owners, escrow, NFTs, offers and rejected-fee claims dispatch under the legacy account policy.
- [x] Proposed in [#514](https://github.com/postfiatorg/postfiatl1v2/pull/514). O9 tests pin v1 raw-key address derivation and the legacy vote-shape refusal. PR #481 already covered the unsupported transfer algorithm receipt.
- [x] Proposed in [#515](https://github.com/postfiatorg/postfiatl1v2/pull/515). Existing v1 SDK backups and transparent transaction builders now carry the validated signing key’s scheme into the signed preimage and envelope. A backup/transfer JSON round-trip verifies against the legacy implementation.
- [ ] After O1–O3 and role-policy approval, bind account policy to signed genesis and carry it through admission, block execution, fee claims, RPC quotes and replay. Add exact lengths, v2 addresses, first-spend binding and scheme-tagged keys together.
- [ ] Build wallet/SDK key and transaction encode/decode, derive/sign/verify, Python CLI and user-facing wallet against shared vectors for the approved format. Keep legacy backup restore and offline signing compatible.
- [ ] Implement approved fees, fallback registration, rotation and retirement. Prove behavior immediately before, at and after each governed transition.
- [ ] Close every remaining inventory area by role. The original 667 rows across 113 files include 63 account, 135 consensus, 68 governance, 86 FastPay, 73 proof-guest, 200 wallet and 42 Python sites. An account allowlist is inappropriate for validator votes, bridge attestations, governance, FastPay committee votes, release signing and uptime. Gate each by its own approved policy. Rebuild guest ELFs and pin new verifying keys under the release process. Handle the separate private-payment circuit under O4.
- [ ] Independent review, archived replay, target-hardware/browser/guest measurements, and launch decision. Retire this milestone after CLI and wallet work through the normal entry points.

## Remaining verification paths

For the two default-context functions tracked by the call-site check, direct ML-65 sign calls fall from 14 to 6 and verify calls from 23 to 8 on the combined slices. The eight verification calls are six in the node wallet/replay file, one vault withdrawal observer check and one PQ shield check. The 667-row inventory also counts other APIs, formats, lengths and frame caps.

| Inventory area | Where the next slice stops |
|---|---|
| Accounts | The node's swap quote builds legacy-sized placeholders at `node/src/atomic_swap_rpc.rs:104`. Nontransfer caps, admission, fee quotes and replay all need the same approved genesis policy. Bridge withdrawal attestations carry an observer signature without a scheme field (`execution/src/nav_vault_asset_execution.rs:1826`). Do not infer one from its length. |
| Wallet and Python | The SDK builders above cover ordinary transactions. The node's legacy key-file helpers and archived preimage selector in `node/src/block_replay_wallet.rs:1276` and `:3757`, browser identity/message protocols and Python genesis/receipt readers retain their versioned formats. New backup recovery requires a scheme-separated SLH derivation and v2 address vectors. Length cannot distinguish the two SLH candidates. |
| Consensus, governance and observers | Domagoj owns the committee/vote/transport transition. Bind the scheme to the historical committee, authenticate the compact tag against the registry, and preserve quorum and signed domains. Governance, release, bridge witnesses and uptime need their own role policy and activation history. PR #514 edits a unit test only. |
| FastPay | Resolve O8 and the owner/voter role lists before changing the binary frame and owner-key identifiers (`node/src/fastpay_rpc_v2.rs:32`, `:425`). Exercise JSON and binary routes against the same cases. |
| Proof guests and private payments | Change validator verification in the finality guests together with committee roots and pinned verifying keys. Decide O4 separately for private-payment spend auth and proof offsets (`types/src/pq_payment.rs:12`). |

## Review evidence

To exercise the reviewed paths on each branch, use `cargo test --locked --release` followed by the arguments below.

| PR | Cargo arguments | Rules exercised |
|---|---|---|
| #512 | `-p postfiat-crypto-provider --features experimental-slh slh_` | Explicit policy, pure-mode context binding, exact errors, hedged signing, all 28 external-pure 256s sigVer cases and 20 keyGen cases |
| #514 | `-p postfiat-crypto-provider r3_r22` and `-p postfiat-ordering-fast r7_legacy` | R3/R22 raw-byte v1 address derivation and R7 legacy vote-shape rejection |
| #515 | `-p postfiat-rpc-sdk --lib` | V1 backup policy, wallet identity and signing, scheme mismatch on swaps and transaction-context binding |
| #516 | `-p postfiat-execution --features experimental-slh slh_transfer_checks` | Both candidates sign and execute transfers under explicit policy. Checks both policies, wrong context, malformed lengths and exact fees. |
| #517 | `-p postfiat-execution --lib` | All migrated executors, exact refusal text and an authenticated ML-DSA-87 fee claim under the legacy policy |

These are the original sprint measurements. The replay row identifies its single-PR binary. The combined release candidate and its archive replay are tracked in [PR #511](https://github.com/postfiatorg/postfiatl1v2/pull/511).

| Command or surface | Result |
|---|---|
| `cargo test --locked --release -p postfiat-crypto-provider -p postfiat-ordering-fast -p postfiat-execution -p postfiat-rpc-sdk` | 684 passed, 0 failed, 3 existing ignores |
| `cargo test --locked --release -p postfiat-crypto-provider -p postfiat-execution --features postfiat-execution/experimental-slh` | 364 passed, 0 failed, 3 existing ignores |
| `cargo test --locked --release -p postfiat-crypto-provider --features mldsa-guest-acceleration` | 24 passed on the provider slice |
| `cargo fmt --all -- --check`, `scripts/test-crypto-callsite-policy`, `scripts/test-public-artifact-policy` | Passed on the combined checkout |
| Python wallet RPC helpers | Six quote/submission serialization tests passed for transfer, payment v2, asset, escrow, NFT and offer |
| Browser wallet | Release WASM built from the combined checkout. Chromium 149 restored an ephemeral v1 backup, signed a transfer with matching inner/outer IDs and 1,952/3,309-byte fields, and rejected a foreign backup ID. |
| `scripts/release-replay-check` | Passed on the #517 release binary (`539383dfa`). Re-executed heights 1–2,259 of the signed `postfiat-wan-devnet-2` archive exported 2026-12-04 15:40:40 UTC. Every state root and receipt ID list matched. Tip state root `14c5088ac2ae98615cba2483cd613a53ac81b0718ec81a9a0c0c91f8ab1894e121bc2268d767ab335db52dd1fedf693b`. Total 1,378 seconds. |

The reset milestone remains open. SLH browser recovery, v2 address interoperability, per-role genesis activation, proof-guest performance and validator fleet behavior require subsequent work.
