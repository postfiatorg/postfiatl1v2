# Orchard private payments v1

**Source revision** `4c467cf3f` · **Historical line references** `db159c4e1`

**Component** `orchard` · **Scope** Testnet-1 source and historical replay · **Status** Independent review open

A native payment proves an upstream Orchard bundle and accounts for its **net** PFT flow. An
AssetOrchard swap proves a **permutation of two whole notes** at a public ratio. A private asset
withdrawal hides which note was spent while publishing the asset, amount and destination. Each
path has its own authorization and disclosure rules. See `crates/privacy_orchard/src/verify.rs:1886-1913`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:1101-1115`
and `crates/types/src/shielded_bridge_governance.rs:680-703`.

**Must** describes an enforced check at the cited boundary. Wallet behavior describes the named
builder. Numbered historical references use the earlier revision. Named functions describe the updated implementation. Versioned crate paths identify external
sources pinned by `Cargo.lock:2737-2740`, `Cargo.lock:4561-4564` and `Cargo.lock:6186-6189`. Byte
counts refer to decoded data unless marked as text. The adapter defines Post Fiat wire types in
front of upstream Orchard. `crates/privacy_orchard/src/lib.rs:1-4`, `crates/privacy_orchard/src/lib.rs:15-22`.

### Which operation can make change?

| Operation | Who supplies the witness | Result |
| --- | --- | --- |
| Native PFT multi-spend | One spending authority for all input notes | One bundle can merge notes, split payments and return exact shielded change. |
| AssetOrchard v5 swap | The full prover has both input and output witnesses. | Two whole notes enter and two leave. |
| AssetOrchard split v1 swap | Each owner proves its own spend and receipt. | Two proofs authorize one exchange. Neither owner can take a partial fill or receive a third note. |

The word **split** in `split_swap.rs` refers to proving work. An issued
note of 10 cannot pay 6 and return 4 through this swap. The two pool IDs
also compete for the same persisted slot. A chain with an initialized
native pool cannot simply select the asset operation for its next payment.

## Wire & State Schemas

`ShieldedActionBatch` contains `batch_id`, `atomic` (default false) and an ordered `actions`
vector. The JSON discriminant is `kind`. The node recomputes the chain-bound batch ID under
`postfiat.shielded_action_batch.v1` or `postfiat.shielded_action_batch.atomic.v2` with the
`shielded` label. `crates/types/src/shielded_bridge_governance.rs:759-805`, `crates/node/src/consensus_artifacts.rs:2591-2634`.

| Wire kind | Public payload | Source |
| --- | --- | --- |
| `orchard_action_v1` | `action_json` encodes one native bundle | `crates/types/src/shielded_bridge_governance.rs:543-545` |
| `orchard_deposit_v1` | Bundle JSON, signed funding transfer, amount, fee, policy ID, disclosure hash | `crates/types/src/shielded_bridge_governance.rs:558-565` |
| `orchard_withdraw_v1` | Bundle JSON, `to`, amount, fee, policy ID, disclosure hash | `crates/types/src/shielded_bridge_governance.rs:548-555` |
| `asset_orchard_ingress_v2` | Signed burn, pool, asset ID, amount, output commitment, encrypted output, optional opening | `crates/types/src/shielded_bridge_governance.rs:607-625` |
| `shielded_swap_v1` | `swap_json` carries the typed swap, including accounting records and pricing claim | `crates/types/src/shielded_bridge_governance.rs:567-571`, `crates/privacy_orchard/src/asset_orchard.rs:1061-1102` |
| `asset_orchard_egress_v1` | Disclosed note, commitment, destination, amount, keys and authorization | `crates/types/src/shielded_bridge_governance.rs:663-677` |
| `asset_orchard_private_egress_v1` | Exit terms, domain, spend fields, binding, proof and signature | `crates/types/src/shielded_bridge_governance.rs:680-703` |
| `asset_orchard_private_primary_issue_v1` and `asset_orchard_private_primary_redeem_v1` | Route, party, reservation, epochs, policy, quantities, expiry, input spend and encrypted output with validity evidence | `crates/types/src/shielded_bridge_governance.rs:705-758` |

Legacy cleartext mint, spend and `asset_orchard_ingress_v1` are refused for live use. Historical
ingress signs a different tuple containing the full note when delivery applies. `crates/node/src/consensus_artifacts.rs:2664-2681`,
`crates/node/src/execution_actions.rs:6006-6030`, `crates/types/src/shielded_bridge_governance.rs:627-643`.

### Pool identity and state

`ShieldedState.orchard` is one optional
`OrchardPoolState`. The native builder defaults to `orchard-v1`. AssetOrchard requires
`asset-orchard-v1`. Once the slot exists, applying a different pool ID fails. The two APIs share this slot. `crates/types/src/shielded_bridge_governance.rs:350-360`, `crates/node/src/lifecycle_queries.rs:64`,
`crates/node/src/orchard_policy_actions.rs:858-867`, `crates/privacy_orchard/src/asset_orchard.rs:18-22`, `crates/node/src/orchard_state_application.rs:78-90`
and `crates/node/src/orchard_state_application.rs:1553-1564`.

| Persistent field | Meaning and checks | Source |
| --- | --- | --- |
| `nullifiers` | The serialized array keeps insertion order. `IndexedNullifiers` rebuilds a `BTreeSet` on load and updates it on append for logarithmic membership. Duplicates remain visible to state verification. | `crates/types/src/shielded_bridge_governance.rs:392-395`, `crates/types/src/shielded_bridge_governance.rs:438-440`, `crates/node/src/shielded_batch_actions.rs:2398-2410` |
| `output_commitments`, `frontier_cache` | Ordered leaves and optional incremental-tree cache. Output commitments must be unique. | `crates/node/src/shielded_batch_actions.rs:2411-2433`, `crates/node/src/orchard_state_application.rs:2476-2540` |
| `encrypted_outputs`, `asset_orchard_outputs` | Native ciphertext components versus typed commitment/ciphertext records. The state checker reconciles record counts and leaf membership. | `crates/types/src/shielded_bridge_governance.rs:454-481`, `crates/node/src/shielded_batch_actions.rs:2424-2498` |
| `root_history`, `accepted_anchors` | Records of root and output count versus distinct anchors used by accepted actions. | `crates/types/src/shielded_bridge_governance.rs:405-407`, `crates/node/src/shielded_batch_actions.rs:2539-2565` |
| `value_balance_total`, `turnstile_deposit_total`, `fee_burn_total`, `withdraw_total` | Signed native net balance and three unsigned cumulative counters. | `crates/types/src/shielded_bridge_governance.rs:408-415` |
| `asset_orchard_balances` | Issued-asset accounting by asset ID, separate from native PFT counters. | `crates/types/src/shielded_bridge_governance.rs:399-404`, `crates/node/src/shielded_batch_actions.rs:2566-2618` |

**Anchor retention.** With no pool the native anchor must equal the empty root. With history, any
recorded root qualifies. With an empty history the fallback is the empty root for zero leaves,
otherwise the current root. Initialization records the starting root. Apply appends a record when
the latest root changes. The tree uses upstream `MerkleHashOrchard` at depth 32. `crates/node/src/orchard_state_application.rs:125-138`,
`crates/node/src/orchard_state_application.rs:2373-2384`, `crates/node/src/orchard_state_application.rs:2447-2474`, `crates/privacy_orchard/src/verify.rs:55`,
`crates/privacy_orchard/src/verify.rs:2602-2650`, `orchard-0.14.0/src/constants.rs:14`.

Persisted state with leaves must have history. Roots must be unique, counts must be nondecreasing
and each root must match its prefix of leaves. The final count must cover every leaf. `crates/node/src/shielded_batch_actions.rs:2655-2734`.

On new chains `orchard_resource_limits_v1` bounds history to the newest **50,000 roots**,
including the starting root until it expires. `append_orchard_root_for_genesis` removes the
oldest records and their accepted anchors together. This is a count of roots, independent of
block age. Wallets must check membership. Nullifiers never expire. Historical genesis files
omit this flag and retain the original root and batch rules for replay.

Before submission, check the witness root against retained history. If it
has expired, first reconcile the old action and its nullifiers. For unspent
inputs, obtain paths to a retained root and rebuild the authorization and
proof. Both split participants need the same replacement anchor. A new
anchor changes their receipt derivation. No fixed number of minutes or
blocks follows from the history limit.

### Execution and resource bounds

| Boundary | Enforced rule | Source |
| --- | --- | --- |
| Native bundle | 1–8 Actions per bundle with production context. One proof covers all Actions. | `crates/privacy_orchard/src/verify.rs:57`, `crates/privacy_orchard/src/verify.rs:120-160`, `crates/privacy_orchard/src/verify.rs:1894-1912`, `crates/privacy_orchard/src/verify.rs:2072-2089` |
| Native action JSON | At most 8 MiB at node execution. The SDK's RPC action JSON limit is 48 KiB. | `crates/node/src/lifecycle_queries.rs:102`, `crates/node/src/execution_actions.rs:6133-6148`, `crates/rpc_sdk/src/protocol_requests.rs:272` |
| Proof and ciphertext wrappers | Native and asset proof ceiling 1,048,576 bytes. Ciphertext bound 4,096 bytes. Native components have tighter exact lengths. | `crates/privacy_orchard/src/types.rs:12-18`, `crates/privacy_orchard/src/asset_orchard.rs:166-175` |
| Atomic shielded batch containing Orchard | 1–3 outer actions. The all-PQ branch has its own limit. | `crates/node/src/consensus_artifacts.rs:2103-2112`, `crates/node/src/consensus_artifacts.rs:2595-2616` |
| Root-account block work | Embedded funding and burn signatures count toward account verification units alongside anchored effects. Genesis overrides the 4,096-unit default. | `crates/node/src/consensus_artifacts.rs:2563-2608`, `crates/node/src/account_block_budget.rs:8-16`, `crates/node/src/account_block_budget.rs:122-129`, `crates/node/src/account_block_budget.rs:138-158`, `crates/types/src/root_accounts.rs:55` |

**Block proof budget.** With `orchard_resource_limits_v1`, a shielded block has one logical
batch and **128 verification units**. `check_orchard_block_budget` in
`crates/node/src/consensus_artifacts.rs` checks it before verification and execution, including
`atomic=false`, before splitting account phases. Each native bundle costs its maximum width
of eight Actions, even for malformed JSON. A swap or private exit costs 16, private primary
issue or redemption costs 32 for two proofs, and ingress or disclosed egress costs one.
The meter charges by outer action kind. One `ShieldedSwapV1` costs 16
units whether it carries a v5 proof or two split proofs. Eight swaps use all
128 units before other limits apply. A ninth fails with
`orchard_block_verification_budget_exceeded`. These weights do not measure
verification time. PQ quotas, account signature units and the atomic shape limit remain separate.
In-process timeouts and verifier concurrency limits remain open.

Atomic execution requires activation. It uses trial ledger and shielded state and publishes both
only if all receipts succeed. Otherwise a would-be success becomes `atomic_batch_aborted`. An
Orchard pause rejects the shielded range with `orchard_pool_paused` except for an isolated atomic
batch of PQ payments. `crates/node/src/execution_actions.rs:5548-5602`, `crates/node/src/execution_actions.rs:5810-5832`.

## Circuit & Verification Parameters

The workspace pins `orchard 0.14.0`, `halo2_gadgets 0.5.0` and a local `halo2_proofs 0.3.2`.
Pallas carries application points. Circuits work over its base field, the scalar field of Vesta.
Halo2's inner-product commitment parameters derive generators publicly using `Halo2-Parameters`.
Circuit key generation needs no secret setup ceremony. Pinning the correct circuit and its fixed
columns remains essential. `Cargo.toml:78`, `Cargo.toml:91-93`, `Cargo.lock:1848-1851`, `Cargo.lock:1886-1888`, `Cargo.lock:2737-2740`,
`third_party/halo2_proofs/src/poly/commitment.rs:38-108`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:135-148`,
`crates/privacy_orchard/src/asset_orchard_action_builders.rs:320-340`.

| Statement | k | Domain rows | Public field elements | Verification source |
| --- | ---: | ---: | ---: | --- |
| Native Action | 11 | 2,048 | 9 per Action | `orchard-0.14.0/src/circuit.rs:74-86`, `orchard-0.14.0/src/circuit.rs:845-859`, `crates/privacy_orchard/src/verify.rs:1907-1912` |
| Full asset swap | 15 | 32,768 | 28 | `crates/privacy_orchard/src/asset_orchard_circuit.rs:106-108`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:135-148` |
| Split v1 swap, each of two legs | 15 | 32,768 | 29 | `crates/privacy_orchard/src/split_swap.rs` · `prove_leg`, `verify_split_proof` |
| Private asset exit or one primary proof | 15 | 32,768 | 13 | `crates/privacy_orchard/src/asset_orchard_circuit.rs:230-243`, `crates/privacy_orchard/src/verify.rs:1195-1218` |

Rows mean `2^k` domain points. Keygen reserves `blinding_factors() + 1` rows. No exact
occupied-row measurement is asserted. The smaller conservation-only proving key is test-only.
Native Orchard allocates ten advice columns. The asset swap and private exit circuits share one
configuration. It allocates nine general and ten Sinsemilla advice columns, a three-lane Poseidon
state and a partial S-box column, with one instance column. `third_party/halo2_proofs/src/poly/commitment.rs:38-46`, `third_party/halo2_proofs/src/plonk/keygen.rs:244`,
`orchard-0.14.0/src/circuit.rs:271-284`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:839-848`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:987-1018`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:1077-1092`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:4151-4163`.

### Native Orchard

The adapter reconstructs `Bundle<Authorized, i64>` with strict proof sizing. For `m` Actions, the
proof is exactly `2720 + 2272m` bytes, hence 7,264 bytes for two Actions. This excludes
signatures, note data and envelope encoding. `crates/privacy_orchard/src/verify.rs:2042-2091`, `orchard-0.14.0/src/lib.rs:108-118`.

| Bundle field | Encoding or constraint | Source |
| --- | --- | --- |
| IDs | `postfiat.privacy.orchard-halo2.v2` and `orchard.action.v2` | `crates/privacy_orchard/src/types.rs:4-5` |
| Header | Pool ID, flags byte, 32-byte anchor, signed `i64` value balance, `u64` fee, optional 48-byte external binding | `crates/privacy_orchard/src/types.rs:820-857`, `crates/privacy_orchard/src/types.rs:260-284` |
| Parallel vectors | Per Action one nullifier, randomized key `rk`, net value commitment `cv_net` and output `cmx`, each 32 bytes, one encrypted output and one 64-byte spend signature. One 64-byte binding signature per bundle. | `crates/privacy_orchard/src/types.rs:6-12`, `crates/privacy_orchard/src/types.rs:858-894` |
| Encrypted output | Matching `cmx`, 32-byte `epk`, 580-byte recipient and 80-byte outgoing ciphertexts, optional 52-byte compact ciphertext | `crates/privacy_orchard/src/types.rs:12-15`, `crates/privacy_orchard/src/types.rs:646-665`, `crates/privacy_orchard/src/types.rs:884-892` |

Instance order is
`anchor, cv_net.x, cv_net.y, nf_old, rk.x, rk.y, cmx, enable_spend, enable_output`. The circuit
checks the old path for a nonzero input, the enable bits for nonzero legs, net value commitment,
randomized authority, old and new commitments and the old nullifier. The new `rho` equals
`nf_old`. `orchard-0.14.0/src/circuit.rs:77-86`, `orchard-0.14.0/src/circuit.rs:287-324`, `orchard-0.14.0/src/circuit.rs:534-645`, `orchard-0.14.0/src/circuit.rs:650-777`.

Sinsemilla commits to `g_d, pk_d, v, rho, psi` with `rcm` under `z.cash:Orchard-NoteCommit`. The
extracted commitment is the point's x-coordinate. Native nullification uses
`ExtractP([mod_r_P(PRF_nf(nk,rho) + psi)] K + cm)` with a two-input `P128Pow5T3` Poseidon PRF.
The formula uses the full commitment point. `orchard-0.14.0/src/constants/fixed_bases.rs:44`, `orchard-0.14.0/src/note/commitment.rs:53-73`,
`orchard-0.14.0/src/note/commitment.rs:97-100`, `orchard-0.14.0/src/note/nullifier.rs:72-81`, `orchard-0.14.0/src/spec.rs:243-246`.

**Verification order.** The adapter checks pool identity, reconstructs the bundle, derives the
authorization context, checks count, verifies the proof, then verifies the RedPallas binding
signature and every spend signature against the same digest. The binding verification key comes
from `sum(cv_net) − ValueCommit(value_balance, 0)`. `crates/privacy_orchard/src/verify.rs:2093-2115`, `crates/privacy_orchard/src/verify.rs:1886-1913`,
`crates/privacy_orchard/src/verify.rs:3215-3248`, `orchard-0.14.0/src/bundle.rs:429-441`.

PR #653 (`842dec9f9`) makes the native key process-wide. `OnceLock` initializes
`VerifyingKey::build` on first use. Upstream selects `FixedPostNu6_2` and derives its VK at
`K=11`. The bundle verifier uses `SingleVerifier` and a Blake2b transcript. `crates/privacy_orchard/src/verify.rs:2117-2134`, `orchard-0.14.0/src/circuit.rs:845-859`,
`orchard-0.14.0/src/bundle.rs:578-582`, `orchard-0.14.0/src/circuit.rs:1068-1080`.

### AssetOrchard key selection

Let `S` be the earliest genesis or governed `asset_orchard_sound_circuits_v1_activation_height`. The IDs use prefixes
`asset_orchard.swap.pricing_bound.` and `asset_orchard.private_egress.`. The proof system is
`postfiat.privacy.asset-orchard-halo2.v1`. The swap schema is
`postfiat-asset-orchard-swap-action-v2` and the action version is 1. `crates/privacy_orchard/src/asset_orchard.rs:18-46`,
`crates/privacy_orchard/src/asset_orchard.rs:156-164`, `crates/node/src/execution_actions.rs:965-970`, `crates/execution/src/nft_escrow_asset_execution.rs:1648-1665`.

| Inclusion height and verifier policy | Swap | Private egress | Primary | Source |
| --- | --- | --- | --- | --- |
| Live, `S` unset or height below `S` | v4 | v2 | v2 | `crates/privacy_orchard/src/verify.rs:818-834`, `crates/privacy_orchard/src/verify.rs:926-961` |
| Archive policy below cutover | v4 or v3 | v2 or v1 | v2 | `crates/privacy_orchard/src/verify.rs:869-876`, `crates/privacy_orchard/src/verify.rs:915-961` |
| Height at or above `S`, including replay | v5 or split v1 | v3 | v3 | `crates/privacy_orchard/src/verify.rs:836-855`, `crates/privacy_orchard/src/verify.rs:879-899`, `crates/privacy_orchard/src/verify.rs:926-945` |

Two exceptions require archive replay and a listed `postfiat-wan-devnet-2` height and batch ID.
Pre-pricing swaps have separate application logic. Pre-repin exits use the recorded anchor and
nullifier directly. The generic `ShieldedSwapAction` fallback returns
`shielded_swap_proof_verifier_unimplemented`. `crates/node/src/execution_actions.rs:6769-6786`, `crates/node/src/block_replay_wallet.rs:1148-1172`,
`crates/node/src/execution_actions.rs:7001-7062`, `crates/node/src/execution_actions.rs:6609-6624`, `crates/node/src/orchard_state_application.rs:1820-1842`,
`crates/privacy_orchard/src/verify.rs:1519-1528`.

The shared Vesta parameter artifact must be 2,097,220 bytes with a little-endian `k=15` header,
the pinned artifact digest and an exact decode. VK caches are separate by generation. Vendored
Halo2 reconstructs keys from pinned assemblies. Each asset proof uses `SingleVerifier` with
`Blake2bRead` and `Challenge255`. `crates/privacy_orchard/src/asset_orchard_circuit.rs:196-207`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:293-300`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:332-424`, `third_party/halo2_proofs/src/plonk/keygen.rs:293-330`,
`crates/privacy_orchard/src/asset_orchard_action_builders.rs:245-340` and `crates/privacy_orchard/src/asset_orchard_action_builders.rs:895-1017`.

| Key | Runtime pinned VK fingerprint | Source |
| --- | --- | --- |
| Split v1 leg 0 | `418a93b84a21e43db1b8bc45924889983fc980e496b92e98f7dd1ebf0cbd6101cddfa9d07d77c05d934b2c70422f039d` | `crates/privacy_orchard/src/split_swap.rs` |
| Split v1 leg 1 | `2518e4bccd90ccc445c11463df98bb891b85d8fcd4d4f77323e080777b2e2bca0885250eab4c3bcf57a46831e0bb4b25` | `crates/privacy_orchard/src/split_swap.rs` |
| Swap v5 | `bb7b76d052d63ddf3ad1ca7ca08a2a81959e65a99460c4eef01101e7781db0494c7d3c8d9c1ae8bebd434ad9115972f2` | `crates/privacy_orchard/src/asset_orchard_circuit.rs:119-120` |
| Swap v4 | `1b38a9d9906cbfce9addf9a500a1b4bec720a33118507946f427a628772fac48f1786bffa390a5254db215fadf7f3460` | `crates/privacy_orchard/src/asset_orchard_circuit.rs:123-124` |
| Swap v3 | `0cd57d13af7cd85965c4be283b40243d0fb582b7d5c99d77237b7f72dd18529879eb776b4ac0cd04bbe2198393c4eb97` | `crates/privacy_orchard/src/asset_orchard_circuit.rs:127-128` |
| Exit v3 | `486b9a03e593c96670849d47519a6b65fb8ff5cf65070ea2a1f97c836f0489f6ed79e265e35406a8cbaa1db4ebfdab70` | `crates/privacy_orchard/src/asset_orchard_circuit.rs:214-215` |
| Exit v2 | `d29cab6577eb9d968ec67d9134844c605f88ddd0241ce1147fc364e882f259a35318b869a95927be3fdb1e2e521ed4cc` | `crates/privacy_orchard/src/asset_orchard_circuit.rs:218-219` |
| Exit v1 | `a5118831487dc46577a66806ce11d3a10b977ce0fd4d12552d9728b6b64e63283266b5fe6adc2d5d75ab3d83e3a38114` | `crates/privacy_orchard/src/asset_orchard_circuit.rs:222-223` |

The release checks compare both fingerprints and metadata against generation-specific pins. `crates/privacy_orchard/src/asset_orchard_circuit.rs:2997-3062`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:3528-3624`.

The fingerprint hashes the Rust debug representation of `vk.pinned()` with SHA3-384 over the role
label, a little-endian `u64` byte length and those bytes. Labels are `asset_orchard_swap_vk` and
`asset_orchard_private_egress_vk`. Metadata `vk_hash` identifies attestation text. Compare
regenerated assemblies as well as fingerprints. `crates/privacy_orchard/src/asset_orchard_circuit.rs:3099-3134`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:3633-3664`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:4026-4032`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:4088-4094`.

## Authorization and funding

### Effect digest

Define `H(d,x) = SHA3-384(UTF8(d) || 0x00 || x)`. The native authorization digest is the first 32
bytes of `H` under `postfiat.privacy.orchard-authorizing-sighash.v1`. Each label and each value
has its own big-endian `u64` length. Integers are big-endian. An absent external hash contributes
an empty value. The ordered fields are

```text
schema, chain_id, genesis_hash, protocol_version, pool_id, proof_system_id,
circuit_id, flags, anchor, value_balance, fee, external_binding_hash, action_count
for each Action in order
    action_index, action.nullifier, action.rk, action.cmx, action.cv_net,
    action.epk, action.enc_ciphertext, action.out_ciphertext
```

The count and indices are `u32`. Proof bytes, signatures and the optional compact copy are
outside this digest. Consensus reconstructs the upstream transmitted note from the ephemeral key
and the two full ciphertexts. `crates/crypto_provider/src/lib.rs:246-256`, `crates/privacy_orchard/src/verify.rs:58-59`, `crates/privacy_orchard/src/verify.rs:207-270`,
`crates/privacy_orchard/src/verify.rs:2047-2062`, `crates/privacy_orchard/src/verify.rs:3297-3341`.

### `orchard_delivery` Binding Rules

Let `D` be the earliest genesis or governed `orchard_deposit_binding_v1_activation_height` and
`I` the corresponding `orchard_ingress_binding_v1_activation_height`. Evaluate both at
**inclusion height**. `Genesis::for_new_chain` sets **`D=I=S=1`**. New chains require delivery, a verified ingress opening and sound circuits from the first block. Historical constructors can leave each height unset. The first switch binds the payer's intent. The second lets validators recompute what an
asset burn put into the tree. `crates/types/src/core_chain.rs:535-548`, `crates/types/src/core_chain.rs:609-621`, `crates/types/src/core_chain.rs:683-713`,
`crates/execution/src/nft_escrow_asset_execution.rs:1594-1610`.

| Funding path | `D` unset or below `D` | At or above `D` | Source |
| --- | --- | --- | --- |
| Native deposit on non-root profile | `orchard_deposit_binding` must be absent | Transfer must sign the recomputed bundle digest | `crates/node/src/orchard_state_application.rs:409-465` |
| Native deposit on root-account profile | Disabled at launch | Disabled at launch | `crates/node/src/orchard_policy_actions.rs:726-732`, `crates/node/src/execution_actions.rs:6270-6278` |
| Asset ingress on non-root profile | `orchard_delivery` must be absent | Required, SHA3-384 | `crates/node/src/orchard_state_application.rs:1465-1489`, `crates/execution/src/entrypoints.rs:1286-1296` |
| Asset ingress on root-account profile | Required, genesis hash algorithm | Still required, same algorithm | `crates/node/src/orchard_state_application.rs:1473-1485`, `crates/types/src/root_accounts/address.rs:7-41` |

**Native deposit, PR #660 (`8a60bb828`).** The signing order avoids a circular dependency on
proof bytes.

1. Build the output bundle. Compute its effect digest with no external binding. Encode labeled
   `schema` and `bundle_effects` using the native framing above. The schema and `H` domain are
   both `postfiat.privacy.orchard.deposit.funding-binding.v1`. `crates/privacy_orchard/src/verify.rs:1915-1968`, `crates/privacy_orchard/src/verify.rs:2283-2305`.
2. When binding is active, the funding transfer signs the 96 lowercase hex characters after
   `postfiat.transfer.orchard-deposit-binding.v1\0` and before a newline. This binds the
   transparent debit to one set of note effects. `crates/types/src/transactions_mempool_receipts.rs:17-39`, `crates/types/src/transactions_mempool_receipts.rs:68-79`.
3. Compute
   `H(d, JSON([d, chain_id, genesis_hash, protocol_version, pool_id, funding_transfer_id, from, amount, fee, policy_id, disclosure_hash]))`
   using `d = postfiat.privacy.orchard.deposit.external-binding.v1`. Authorize the bundle with
   this external hash. This direction also applies to legacy funding. `crates/node/src/orchard_policy_actions.rs:835-904`,
   `crates/node/src/orchard_policy_actions.rs:3450-3471`, `crates/privacy_orchard/src/verify.rs:2306-2327`.
4. Apply recomputes both applicable bindings. Early, missing or unequal funding digests yield
   `orchard_deposit_binding_not_active`, `orchard_deposit_binding_missing` or
   `orchard_deposit_binding_mismatch`. A standalone bound transfer is refused. `crates/node/src/orchard_state_application.rs:437-464`,
   `crates/node/src/orchard_state_application.rs:525-557`, `crates/execution/src/entrypoints.rs:532-544`.

**Asset ingress.** Let `J` be compact `serde_json` encoding of
`[pool_id, asset_id, amount, output_commitment, encrypted_output, commitment_opening]`. An absent
opening occupies the last position as JSON `null`. A present object uses declaration order
`g_d, pk_d, rho, psi, rcm`. Hash the following bytes with the algorithm above and encode the
48-byte result as lowercase hex.

```text
digest input     ASCII("postfiat.account.orchard.delivery.v1") || 0x00 || J
burn suffix      ASCII("postfiat.account.orchard-delivery.v1") || 0x00 || ASCII(hex_digest)
```

The dot and hyphen distinguish the two domains. The signed burn already carries owner, issuer,
asset ID and amount. Execution compares the signed optional digest with the one supplied by the
paired ingress. A standalone burn has no paired digest. Rejected-fee handling excludes both bound
funding forms. `crates/types/src/shielded_bridge_governance.rs:607-625`, `crates/types/src/shielded_bridge_governance.rs:645-660`,
`crates/types/src/transactions_mempool_receipts.rs:578-617`, `crates/node/src/orchard_state_application.rs:1509-1524`, `crates/execution/src/entrypoints.rs:1220-1247`,
`crates/execution/src/entrypoints.rs:1286-1296`, `crates/execution/src/rejected_fee_claim.rs:271-277`, `crates/execution/src/rejected_fee_claim.rs:375-380`.

| Opening rule | Unset `I` | Scheduled, below `I` | At or above `I` | Source |
| --- | --- | --- | --- | --- |
| Ingress v2 | Refuse an opening | Verify if supplied | Require and verify | `crates/node/src/execution_actions.rs:6406-6438` |
| Disclosed exit | Historical policy path | Historical policy path | Apply governed exit policy without policy fields | `crates/node/src/execution_actions.rs:6463-6494` |

The node builder includes an opening as soon as `I` is scheduled. Thus a signature can cover a
verified opening before `I`, and a required delivery can cover `null` while `I` is unset. Signing
the tuple alone gives no proof of commitment correctness. `crates/node/src/orchard_policy_actions.rs:1114-1130`, `crates/node/src/execution_actions.rs:6439-6453`.

### Wallet and gateway

PR #682 (`797bd1040`) exposes `orchard_delivery_hash` on root-account chains and reports
effective heights and activation at the finalized tip. Builders consider the next height. At tip
`D−1`, an inactive tip flag can coexist with mandatory delivery on the next block. `crates/types/src/core_chain.rs:1164-1182`,
`crates/node/src/lifecycle_queries.rs:1882-1893`, `wallet-proxy/navswap-shielded.js:1335-1423`, `wallet-web/src/lib/shielded-navswap.js:1228-1262`.

The r9 changes (`1699e9b97`) distinguish unknown status from positive evidence that binding is
inactive. On non-root chains the proxy rejects an omitted height in the unscheduled branch. It
withholds the signable operation until required delivery data exists and rechecks the submitted
digest. The web builder refuses unspecified state and computes the digest from the intended local
output. The browser rejects SHA-384 even though the chain type supports it. `wallet-proxy/navswap-shielded.js:1376-1408`, `wallet-proxy/navswap-shielded.js:1613-1649`,
`wallet-proxy/navswap-shielded.js:1775-1799`, `wallet-web/src/lib/shielded-navswap.js:1128-1140`, `wallet-web/src/lib/shielded-navswap.js:1185-1225`,
`wallet-web/src/lib/shielded-navswap.js:1437-1505`, `wallet-web/src/lib/shielded-navswap.js:1610-1638`.

## Native state transitions

Write `b` for the signed bundle value balance, positive when value leaves the pool. Write `A` for
principal, `f` for the envelope or spend fee and `t` for the deposit funding transfer's own fee.
Amounts are integer atoms.

| Operation | Required relation | Accepted effect | Source |
| --- | --- | --- | --- |
| Deposit | `A > 0`, `b = −A`, inner fee zero, transfer amount `A + f` to `FEE_COLLECTOR_ADDRESS` | Funding debit includes `t`. Remove `A + f` from the sink, add a deposit event and credit `A` to the shielded budget. Receipt fees are `f + t`. | `crates/node/src/orchard_policy_actions.rs:3529-3547`, `crates/node/src/orchard_state_application.rs:481-526`, `crates/node/src/orchard_state_application.rs:558-605`, `crates/node/src/orchard_state_application.rs:840-914` |
| Plain bundle, zero fee | `b ≤ 0` | Zero net flow or consume `−b` from unused target-pool deposit/migration budget. No external debit in this path. | `crates/node/src/orchard_state_application.rs:1-36`, `crates/node/src/orchard_state_application.rs:140-186`, `crates/node/src/orchard_state_application.rs:308-327` |
| Private spend, positive fee | `b = f > 0` within issued value and at least the resource minimum | Burn `f` from the pool. The native builder merges inputs, splits payments and returns shielded change. | `crates/node/src/orchard_state_application.rs:328-381`, `crates/privacy_orchard/src/verify.rs:2353-2456` |
| Withdrawal | `b = A + f > 0` within issued value, `A > 0`, matching inner and outer fees | Burn `f`, credit `A` to the bound transparent destination after pool acceptance. The builder supports shielded change. | `crates/node/src/orchard_state_application.rs:615-722`, `crates/node/src/orchard_state_application.rs:778-804`, `crates/privacy_orchard/src/verify.rs:2483-2579` |

**Native composition.** `orchard_build_multi_spend_action` accepts 1–8 distinct
positive notes controlled by the same spending key at one anchor. Check each
path. Sum inputs with checked arithmetic through the signed 64-bit maximum.
Pay one or more positive outputs. Subtract the fee and payments exactly once.
Reject a deficit. For a positive remainder require a shielded change address
and add exactly one change note with a zero memo. Omit zero change. Payments
and change together may not exceed eight outputs. Verify the resulting
bundle's public value balance equals the fee.

In `verify.rs`, `native_multi_spend_merges_splits_and_returns_exact_change`
builds two inputs of 10 and recovers outputs of 12, 6 and 1. The remaining
1 is the public fee. This fixture tests bundle construction and verification.
Its fee of 1 falls below the node minimum of 2. For the same payments and
fee 2 the arithmetic leaves zero change, subject to all node checks.

| Builder condition | Error |
| --- | --- |
| Duplicate commitment, zero input or payment, sum above `i64::MAX`, or eight payments plus change | `invalid_orchard_composition` |
| Witness names another anchor or the reconstructed path resolves elsewhere | `anchor_mismatch` |
| Fee exceeds total inputs | `fee_exceeds_note_value` |
| Payments exceed inputs less fee | `recipient_value_exceeds_spendable_value` |
| Positive remainder with a free output slot but no change address | `missing_change_address` |

For a deposit, execution checks the transfer domain, signature, next sequence, minimum transfer
fee, funds and reserve. The node rejects a repeated turnstile event. It applies the transfer and
pool update on copies and verifies the resulting state before publishing it. This pairing also
holds in a non-atomic outer batch. `crates/execution/src/entrypoints.rs:459-504`, `crates/execution/src/entrypoints.rs:564-627`, `crates/execution/src/entrypoints.rs:654-743`,
`crates/node/src/orchard_state_application.rs:825-914`.

Native policies are `postfiat.orchard.deposit.v1` and `postfiat.orchard.withdraw.v1`. Their
disclosure strings can be empty or 96 hex characters. The withdrawal external hash uses
`d = postfiat.privacy.orchard.withdraw.external-binding.v1` and
`H(d, JSON([d, chain_id, genesis_hash, protocol_version, pool_id, to, amount, fee, policy_id, disclosure_hash]))`.
Root chains require a canonical root destination. `crates/node/src/lifecycle_queries.rs:65-66`, `crates/node/src/orchard_policy_actions.rs:3411-3437`,
`crates/node/src/orchard_policy_actions.rs:4066-4126`, `crates/node/src/orchard_state_application.rs:615-656`.

The resource minimum is `max(2, ceil(weight / 1,048,576))`. Weight counts identifier lengths,
fixed header fields, optional binding, proof, signatures, commitments, keys and ciphertext
components including the repeated `cmx` and any compact bytes. Deposits charge the resource fee
outside the bundle. Withdrawals add 10 for a new account and require the recipient's resulting
balance to reach the reserve of 10. `crates/node/src/lifecycle_queries.rs:67-69`, `crates/node/src/orchard_state_application.rs:2304-2371`,
`crates/node/src/orchard_state_application.rs:569-581`, `crates/node/src/orchard_state_application.rs:691-776`, `crates/execution/src/entrypoints.rs:142-143`.

Every accepted native bundle appends its nullifiers, commitments and ciphertext records,
remembers the anchor, updates applicable counters and records the new root. Duplicate nullifiers
or commitments within the bundle or against state fail first. `crates/node/src/orchard_state_application.rs:54-125`, `crates/node/src/orchard_state_application.rs:187-262`.

### Native viewing and recovery

The ZIP 32 helper uses coin type 1 and account indices below `2^31`. A raw address is 43 bytes.
The scanner accepts a spending key or a 96-byte full viewing key, derives the external incoming
viewing key and pairs each output with its Action nullifier for trial decryption. It reports
matching values, memos and note nullifiers, separating malformed records from nonmatches. `crates/privacy_orchard/src/verify.rs:60-62`,
`crates/privacy_orchard/src/verify.rs:2930-2954`, `crates/privacy_orchard/src/verify.rs:2987-3085`.

The upstream plaintext is `0x02`, 11-byte diversifier, 8-byte value, 32-byte `rseed` and 512-byte
memo. Upstream uses ChaCha20-Poly1305. Spend, change and withdrawal change outputs use the
sender FVK’s external OVK for outgoing recovery. The native deposit and output APIs take a
32-byte sender OVK. Transparent funding has no Orchard FVK, so the CLI creates and reuses
`orchard-outgoing-viewing-key.bin` in the local data directory. Back it up privately. It enables
outgoing recovery across that directory’s deposits. Historical deterministic test vectors
keep their old encoding. See `native_output_ovk` and `orchard_build_output_action_with_external_binding_rng`.

## AssetOrchard note and ingress

### Domain and opening

In this section `L(x)` means `u32le(len(x)) || x`. `F(dst,x)` takes the first 32 bytes of
SHA3-512 over `postfiat.hash_to_pallas_base.v1 || L(dst) || L(x) || u32le(counter)`. Start at
zero and retry until canonical. Scalar derivation uses `postfiat.hash_to_pallas_scalar.v1` and
also rejects zero. `C(name)` uses `F` with `postfiat.asset_orchard.const.v1`. `crates/privacy_orchard/src/asset_orchard.rs:189-195`,
`crates/privacy_orchard/src/asset_orchard.rs:2347-2372`, `crates/privacy_orchard/src/asset_orchard.rs:4143-4203`, `crates/privacy_orchard/src/asset_orchard.rs:4361-4374`.

| Quantity | Derivation | Source |
| --- | --- | --- |
| `genesis32` | SHA3-256 of `postfiat.asset_orchard.chain_genesis_32.v1` and `L(decoded genesis hash)`, 48 bytes before framing | `crates/privacy_orchard/src/verify.rs:787-816` |
| `pool_domain` | `F` under `postfiat.asset_orchard.pool_domain.v1` over framed chain ID, `genesis32`, protocol `u32le`, framed pool ID and note version `u16le(1)` | `crates/privacy_orchard/src/asset_orchard.rs:1412-1424`, `crates/privacy_orchard/src/asset_orchard.rs:2322-2345` |
| `AssetTag` | SHA3-384 of `postfiat.asset_orchard.asset_tag.v1` followed by `L(canonical asset ID text)`. First two 16-byte chunks become little-endian `u128` limbs. Reject the all-zero pair. | `crates/privacy_orchard/src/asset_orchard.rs:192`, `crates/privacy_orchard/src/asset_orchard.rs:2136-2176` |
| `psi`, `rcm` | From `rseed || field_enc(rho)` under `postfiat.asset_orchard.rseed.psi.v1` for the base field and `postfiat.asset_orchard.rseed.rcm.v1` for a nonzero scalar | `crates/privacy_orchard/src/asset_orchard.rs:194-195`, `crates/privacy_orchard/src/asset_orchard.rs:2374-2392` |

The note message packs little-endian bits in order

```text
pool_domain[255]  tag.lo[128]  tag.hi[128]  g_d[256]  pk_d[256]
value[64]         rho[255]     psi[255]     zero padding[3]
```

This gives 1,597 message bits, padded to 1,600, or 160 ten-bit Sinsemilla words. The layout has
six 250-bit pieces and a final 100-bit piece. The domain is
`postfiat.asset_orchard.note_commit.v1`. `cmx` extracts the commitment point's x-coordinate. Host
validation rejects zero value, identity points and zero `rcm`. `crates/privacy_orchard/src/asset_orchard.rs:165`, `crates/privacy_orchard/src/asset_orchard.rs:182-187`,
`crates/privacy_orchard/src/asset_orchard.rs:3883-3941`, `crates/privacy_orchard/src/asset_orchard.rs:3967-4013`,
`crates/privacy_orchard/src/asset_orchard_sinsemilla.rs:146-159`, `crates/privacy_orchard/src/asset_orchard_sinsemilla.rs:191-210`, `Cargo.lock:4561-4564`,
`sinsemilla-0.1.0/src/lib.rs:24`.

The wallet derives `g_d`, `nk`, `rivk` and the spend key from the note seed. `ivk` is the
Sinsemilla short commitment to `ak.x` and `nk` with `rivk` under `z.cash:Orchard-CommitIvk`. The
relation is `pk_d = [ivk]g_d`. Spend authority also requires `rk = ak + [alpha]SpendAuthG`. The
circuit constrains both coordinates of `rk`, the derived transmission key and the root calculated
from the input leaf. `crates/privacy_orchard/src/asset_orchard.rs:696-767`, `crates/privacy_orchard/src/asset_orchard.rs:2394-2424`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:1869-1939`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:2040-2069`.

Define `P(name, fields)` as the width-3, rate-2 `P128Pow5T3` sponge, initially zero. Absorb
`C(name)`, field count and fields in pairs, padding a missing lane with zero. Take state lanes 0
and 1 after the last permutation. `P1` takes lane 0. The circuit uses `Pow5Chip`. `crates/privacy_orchard/src/asset_orchard.rs:177-178`,
`crates/privacy_orchard/src/asset_orchard.rs:4014-4037`, `crates/privacy_orchard/src/asset_orchard.rs:4058-4089`,
`crates/privacy_orchard/src/asset_orchard_circuit.rs:1077-1087`.

* **Nullifier** uses `P1` under `postfiat.asset_orchard.nullifier.v1` on
  `[C("asset_orchard_note_version_1"), pool_domain, nk, rho, psi, cmx]`. `crates/privacy_orchard/src/asset_orchard.rs:196-197`,
  `crates/privacy_orchard/src/asset_orchard.rs:219`, `crates/privacy_orchard/src/asset_orchard.rs:2426-2474`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:2273-2311`.
* **Swap output rho** uses `P1` under `postfiat.asset_orchard.output_rho.v1` on pool domain,
  anchor, both nullifiers, both coordinate pairs of the randomized keys and output index 0 or 1.
  The ordinary ingress builder derives `rho` from the seed under
  `postfiat.asset_orchard.wallet_note.rho.v1`. `crates/privacy_orchard/src/asset_orchard.rs:719-722`, `crates/privacy_orchard/src/asset_orchard.rs:2498-2535`,
  `crates/privacy_orchard/src/asset_orchard_circuit.rs:1812-1868`.

### Ciphertext and receipt

All new builders emit **`PFAOENC2`**. After the eight-byte magic come a 32-byte ephemeral
Pallas point, 12-byte nonce, 48-byte wrapped content key and ChaCha20-Poly1305 ciphertext
with a 16-byte tag. The sender samples nonzero `esk`, sets `epk = [esk]g_d` and derives the
content key from the v2 SHA3-256 domain, chain ID, genesis hash, protocol version, commitment,
`epk`, `pk_d` and `[esk]T`. Here `T = [ivk_v2]g_d` is the recipient’s separate transmission
point. The recipient computes the shared point as `[ivk_v2]epk`. A separate
OVK-derived key wraps the content key. Authentication binds context, magic and the wrapped key.
See `encrypt_view` and `AssetOrchardViewingKey` in `crates/privacy_orchard/src/asset_orchard_note_encryption.rs`.

**Custody boundary.** `AssetOrchardViewedNote` contains the asset, amount, diversifier,
recipient points, tag, `rho`, `psi`, `rcm`, `rseed` and memo (empty by default). It excludes
`ask`, `nk`, `rivk` and the wallet seed. The spend wallet regenerates its keys locally and
checks the recovered opening. A per-note reporting key can read incoming notes and recover
the output paid from that input on swaps or primary operations. Ingress uses the recipient
OVK for self-recovery. The reporting API verifies the opening and commitment, and returns no
spend authority. This is a custom format, distinct from ZIP 224 wire encoding.

Only the legacy seed scanner reads **`PFAOENC1`** wallet plaintexts. Never reuse historical
seeds for new notes or export their viewing keys. Legacy ciphertexts contain spending material
so v2 derives a distinct incoming scalar and never exports the legacy IVK. Use a fresh per-note seed.

### Asset ingress transition

1. Check pool, 96-hex asset ID, nonzero amount, canonical commitment, ciphertext bound and magic.
   Burn kind, source/owner, asset and amount must agree. This check cannot establish successful
   recipient decryption. `crates/types/src/core_chain.rs:331`, `crates/node/src/orchard_policy_actions.rs:3621-3683`.
2. Apply the `I` rule. For an opening, parse the points, fields and scalar, derive the tag from
   the public asset and recompute `cmx` using the public amount and local pool domain. Missing,
   malformed or mismatched required openings fail. This step is a public recomputation with no
   Halo2 ingress proof. `crates/node/src/orchard_policy_actions.rs:3685-3773`, `crates/privacy_orchard/src/asset_orchard.rs:608-645`.
3. Check pool identity, duplicate commitment and the active `ShieldedEntry` asset gate. Execute
   the signed burn with the expected delivery in a trial ledger. For applicable Solana exit
   series the accounting delta includes the paired credit. `crates/node/src/orchard_state_application.rs:1553-1625`,
   `crates/execution/src/issued_asset_ledger_helpers.rs:810-846`, `crates/execution/src/entrypoints.rs:1220-1247`, `crates/execution/src/entrypoints.rs:1569-1582`.
4. Append the leaf and encrypted record, increment ingress and live totals, update the root and
   verify state. Commit both copies and carry the burn receipt's fee accounting forward. No spend
   nullifier is added. `crates/node/src/orchard_state_application.rs:1627-1669`, `crates/node/src/orchard_state_application.rs:1361-1405`.

## Asset swap and withdrawal statements

The following constraint descriptions refer to the post-cutover circuits. Earlier keys retain
their own constraint systems for replay. The legacy verifier types refuse synthesis. `crates/privacy_orchard/src/asset_orchard_legacy_circuits.rs:119-162`.

### Public instance layout

Rows below are zero-based in the single instance column. The host supplies these fields to the
verifier. `crates/privacy_orchard/src/asset_orchard.rs:2627-2665`, `crates/privacy_orchard/src/asset_orchard.rs:2679-2701`.

| Swap rows | Meaning | Private exit rows | Meaning |
| --- | --- | --- | --- |
| 0–1 | Pool domain, anchor | 0–1 | Pool domain, anchor |
| 2–3 | Two nullifiers | 2 | Nullifier |
| 4–7 | `rk0.x, rk0.y, rk1.x, rk1.y` | 3–4 | `rk.x, rk.y` |
| 8–9 | Two new `cmx` values | 5–6 | Asset tag low and high |
| 10–15 | Three hash limbs per ciphertext | 7–8 | Amount and zero fee |
| 16 | Zero fee | 9–10 | Exit binding |
| 17–20 | Base then quote tag limbs | 11–12 | Exit action context |
| 21–22 | Numerator, denominator | | |
| 23–25 | Pricing claim hash limbs | | |
| 26–27 | Swap action context | | |
| 28 | Split v1 only, the same binding appended to each leg's instance | | |

Each ciphertext digest is SHA3-384 over `postfiat.asset_orchard.encrypted_output_hash.v1`, the
one-byte output index and `L(ciphertext)`. The claim digest uses SHA3-384 over
`postfiat.asset_orchard.pricing_claim.v1`, epoch, decoded reserve packet hash, numerator,
denominator, framed mode, band and the four tag limbs. Digests split into three little-endian
128-bit limbs. `crates/privacy_orchard/src/asset_orchard.rs:198`, `crates/privacy_orchard/src/asset_orchard.rs:1144-1180`,
`crates/privacy_orchard/src/asset_orchard.rs:2575-2605`.

Both action contexts use `P` with five initial constants for proof system, circuit, schema, pool
and note version. The context deliberately retains the swap v3 and exit v1 **binding IDs** across
generations. Dispatch and signatures use the recorded circuit ID. Changing those initial
constants would change replay inputs. `crates/privacy_orchard/src/asset_orchard.rs:48-54`, `crates/privacy_orchard/src/asset_orchard.rs:199-205`,
`crates/privacy_orchard/src/asset_orchard.rs:3290-3304`, `crates/privacy_orchard/src/asset_orchard.rs:3387-3404`.

* Swap `postfiat.asset_orchard.h_action.v1` adds rows 0–25 and `C("pricing_claim_version:1")`.
  That gives 32 fields, 34 with domain and count. The two encoded output fields form the 64-byte
  `swap_binding_hash`. `crates/privacy_orchard/src/asset_orchard.rs:2703-2755`, `crates/privacy_orchard/src/asset_orchard.rs:2814-2822`,
  `crates/privacy_orchard/src/asset_orchard_circuit.rs:1560-1575`.
* Exit `postfiat.asset_orchard.private_egress.h_action.v1` adds rows 0–10, giving 16 fields, 18
  with domain and count. Rows 9–10 are inputs to this hash. `crates/privacy_orchard/src/asset_orchard.rs:2824-2870`,
  `crates/privacy_orchard/src/asset_orchard_circuit.rs:857-909`.

### Swap verification and application

#### Split v1 with two owners

**Independent proving.** For separate owners, use `asset_orchard.swap.split.v1`
under the sound-circuit policy. The wallet API is in
[split_swap.rs](../../crates/privacy_orchard/src/split_swap.rs). The two-wallet
convenience builder and CLI remain for a single custodian.

1. Each wallet calls `AssetOrchardSwapLeg::prepare` locally with the original
   v2 ciphertext, its note and a fresh seed for its own receipt. Keep the
   opening, Merkle witness, `rseed`, `nk`, viewing and spend keys local.
   Exchange only `SplitInput` (anchor, nullifier, randomized verification
   key and blinded accounting commitment). Require a common anchor.
2. Derive each receipt rho from the common domain, anchor, ordered nullifiers,
   randomized keys and position. Exchange `SplitOutput` (commitment and
   ciphertext). The receiving wallet encrypts its own output. Construct the
   same proposal with the agreed pricing claim. Share a fresh independent
   nonzero field blind over an authenticated private channel.
3. Each wallet proves its own spend and receipt at k=15. Both circuits enforce
   pricing and conservation and expose the same extra instance field at row
   28. It commits the blind and the twelve ordered input and output tag/value
   fields under `postfiat.asset_orchard.split.values.v1` with Poseidon.
   This equality binds the private terms across the proofs. Public accounting
   points alone cannot establish equality of the note openings.
4. Concatenate the two equal-width contributions in role order. Each starts
   with the 32-byte binding. Require equal bindings, both pinned verification
   keys and complete proof consumption. Each owner verifies the proofs,
   domain, agreed price, local spend and decrypted receipt before signing.
   Assemble both signatures over the same action. Reject reordered signatures,
   altered terms and pre-cutover use. Neither peer needs the other's witness.

**Wire checks.** `split_proposal` pairs output 0 with input 1's accounting
point and output 1 with input 0's. That reversal exposes the pairing of
points within the action. It supplies no proof of their openings.
`attach_split_proofs` verifies the pair before installing it.
`verify_split_proof` rejects odd lengths and lengths at most 64 bytes.
It halves the byte string, checks the two prefixes for equality, decodes
one canonical field element and verifies both remaining transcripts with
their respective pinned keys. Trailing bytes on either leg fail. The
common blind stays with the participants. A missing proof or signature
leaves the exchange incomplete.

#### Full v5 circuit and shared host checks

The full v5 prover supplies all four note openings. Each split circuit
supplies only the local input and receipt openings and commits to the
same ordered terms as its peer. The split builder sets the exchange
selector to true. The following permutation describes the full circuit.

1. **Conservation.** One Boolean `s` is equality-constrained across the low tag, high tag and
   value rows. For each component `out0 = in0 + s(in1 − in0)` and `out1 = in1 + s(in0 − in1)`.
   The relation permits identity or exchange. Tags are nonzero pairs of 128-bit limbs and values
   are nonzero 64-bit integers. It cannot split or combine notes. The circuit fixes the fee to
   zero and distinguishes the nullifiers and the output commitments. `crates/privacy_orchard/src/asset_orchard_circuit.rs:301-303`,
   `crates/privacy_orchard/src/asset_orchard_circuit.rs:1101-1178`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:1214-1222`,
   `crates/privacy_orchard/src/asset_orchard_circuit.rs:1292-1343`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:1428-1473`.
2. **Pricing.** The proof binds the input tags to the ordered public pair. For base and quote
   amounts `B,Q` and positive claim terms `n,d` it requires `B n = Q d + r` and
   `r + slack + 1 = d`. Both residuals fit 32 bits. Thus `Q = floor(B n / d)` with the additional
   residual bounds. The claim's policy band is checked outside the circuit. `crates/privacy_orchard/src/asset_orchard.rs:1104-1142`,
   `crates/privacy_orchard/src/asset_orchard_circuit.rs:112`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:1224-1251`,
   `crates/privacy_orchard/src/asset_orchard_circuit.rs:1482-1559`.
3. **Note binding.** The full shape recomputes four commitments, constrains each input's path,
   nullifier and authority and derives both output `rho` values. `crates/privacy_orchard/src/asset_orchard_circuit.rs:1574-1625`,
   `crates/privacy_orchard/src/asset_orchard_circuit.rs:1731-1810`.
4. **Accounting records.** Each record carries a point `[amount]G(tag) + [blinding]H`.
   The full builder balances blindings across both sides. Split v1 reuses the reversed input points. Only outputs name their commitments. For new
   inputs the JSON omits `output_commitment` and the signed length is zero. Historical
   labeled records retain their original preimage. Validators check counts, output correspondence
   and point sums. These records sit outside the 28 common proof fields. Conservation comes from the
   circuit. See `swap_accounting_from_openings` and `validate_accounting_records`.
5. **Authorization.** Recompute the binding. Both RedPallas signatures cover SHA3-256 under
   `postfiat.asset_orchard.swap.sighash.v1` over version, chain and circuit context, anchor,
   nullifiers, keys, commitments, ciphertexts, accounting records, binding and fee. The proof and
   enclosing batch ID are outside this preimage. Check both signatures and the pinned proof. `crates/privacy_orchard/src/asset_orchard.rs:1345-1354`,
   `crates/privacy_orchard/src/asset_orchard.rs:1450-1462`, `crates/privacy_orchard/src/asset_orchard.rs:3273-3342`, `crates/privacy_orchard/src/verify.rs:1018-1073`.

For policy ratio `p/q`, require `10000 × abs(nq − pd) ≤ band_bps × pd` using checked `u128`
arithmetic. Reject halted policies or differing epochs, packets, bands or tag pairs. `crates/privacy_orchard/src/verify.rs:427-511`.

| Pricing branch | Ledger evidence required | Source |
| --- | --- | --- |
| NAV | Resolve the NAV base, quote and profile. Use finalized NAV per unit over 1,000,000 below height 608 and 100,000,000 thereafter. Governed enforcement additionally requires a settlement route, `at_nav_with_band` and freshness under the governed or profile age bound when present. | `crates/node/src/execution_actions.rs:7073-7081`, `crates/types/src/core_chain.rs:136-141`, `crates/node/src/execution_actions.rs:7251-7256`, `crates/node/src/execution_actions.rs:7296-7358`, `crates/node/src/execution_actions.rs:7363-7430`, `crates/node/src/asset_orchard_pricing_reads.rs:18` |
| `negotiated` | Exactly one active matching FX fix, zero fee, matching pair and policy, one active reservation for packet and action binding, and remaining fill capacity. | `crates/node/src/execution_actions.rs:7141-7249` |

After pricing, check pool, anchor and uniqueness. Append two nullifiers, two commitments and
their ciphertexts and update the root without changing per-asset live totals. Restore prior
shielded state on apply or verification error. Only an accepted negotiated swap advances the fill
count and marks its reservation filled. `crates/node/src/orchard_state_application.rs:1109-1228`, `crates/node/src/execution_actions.rs:6947-6998`,
`crates/node/src/execution_actions.rs:7432-7446`.

### Asset egress and disclosure

**Compliance boundary.** When the asset gate is active, entry checks the sender and exit
checks the recipient. Both require `Allow`. Return-only, hold and reject outcomes refuse
the movement. The separate shielded predicate registry exists as a schema and fixtures.
`crates/execution/src/issued_asset_ledger_helpers.rs:810-846`,
`crates/execution/src/issued_asset_ledger_helpers.rs:864-909`, `docs/privacy/shielded-asset-predicates.md:8-10`.

**Private exit.** First resolve the latest effective policy for the asset, breaking height ties
by later amendment. An active record requires exact `policy_id` and `disclosure_hash` equality.
After global activation an asset without a record fails with
`asset_orchard_egress_policy_not_governed`. A record accepts a nonzero 48-byte lowercase hex
schema hash and a 1–31 byte policy ID in `[a-z0-9._-]`. `crates/types/src/shielded_bridge_governance.rs:251-267`, `crates/types/src/shielded_bridge_governance.rs:3174-3201`,
`crates/types/src/shielded_bridge_governance.rs:3229-3249`, `crates/node/src/execution_actions.rs:6512-6549`, `crates/node/src/execution_actions.rs:6582-6608`.

The [disclosure schema](asset-orchard-private-egress-disclosure-schema-v1.md) uses
`H("postfiat.asset_orchard.private_egress.disclosure.v1", canonical_fixture_bytes)`. The pinned
result is
`7a585bbd6b5682e0d4fe72bfafa7d7b2c0a19de73924429ef7b9e22c5e1dfa52be7c2de0804e7889900a8a32f9448831`.
The fixture is compact UTF-8 JSON with recursively sorted keys and no trailing newline.
The hash identifies the disclosure schema, shared by exits under that policy. Consensus
compares it against the governed record. `crates/node/tests/fixtures/private-egress-disclosure-schema-v1.json:1`,
`crates/node/src/tests/asset_orchard_egress_policy_tests.rs:383-397`.

The node checks recipient format, asset tag, positive amount and zero fee. `exit_binding_hash`
uses `P` under `postfiat.asset_orchard.private_egress.exit_binding.v1` on protocol identifiers,
chain, genesis, protocol version, pool domain, destination, asset ID, amount, fee, policy and
disclosure hash. The verifier recomputes that binding and checks the randomized spend signature
and one pinned proof. The signature uses `postfiat.asset_orchard.private_egress.sighash.v1` and
SHA3-256. `crates/node/src/orchard_policy_actions.rs:3926-3977`, `crates/privacy_orchard/src/asset_orchard.rs:203-205`,
`crates/privacy_orchard/src/asset_orchard.rs:2953-3002`, `crates/privacy_orchard/src/asset_orchard.rs:3387-3423`, `crates/privacy_orchard/src/verify.rs:1396-1498`.

The proof binds the full note value to the public amount. Apply checks the retained anchor and
fresh nullifier, credits the public issued balance subject to the active `ShieldedExit` asset
gate and trustline rules, debits the asset pool and records the nullifier. There is no change
leaf. The private payload omits the input commitment, position, opening, `nk` and spend key. `crates/privacy_orchard/src/asset_orchard_circuit.rs:877-940`,
`crates/types/src/shielded_bridge_governance.rs:680-703`, `crates/execution/src/issued_asset_ledger_helpers.rs:864-938`,
`crates/node/src/orchard_state_application.rs:1882-1998`.

**Disclosed exit.** This path publishes the commitment, opening, `nk`, `rivk`, verification key
and randomizer. It checks authorization and actual commitment membership directly. It credits the
destination, debits live value and nullifies. From `I`, the absence of policy fields precludes
satisfying an active asset record. `crates/types/src/shielded_bridge_governance.rs:663-677`, `crates/node/src/orchard_policy_actions.rs:3864-3924`,
`crates/node/src/orchard_state_application.rs:1680-1773`, `crates/node/src/execution_actions.rs:6463-6490`.

**Private primary issue and redeem.** These use two one-note proofs. The outer spend consumes
settlement for issue or NAV for redeem. The inner validity proof uses the new commitment's
singleton anchor. The route checks policy, expiry, capacity and price. B23-enabled routes refuse
private redemption. Successful application updates route state, debits the input asset, credits
the other asset, records the outer nullifier and appends the encrypted output and root together. `crates/privacy_orchard/src/verify.rs:1217-1298`,
`crates/execution/src/nav_vault_asset_execution.rs:5774-5878`, `crates/execution/src/nav_vault_asset_execution.rs:5993-6102`,
`crates/node/src/orchard_state_application.rs:2101-2183`, `crates/node/src/orchard_state_application.rs:2184-2293`.

## Turnstile & Privacy Invariants

| Invariant | Enforced relationship | Source |
| --- | --- | --- |
| Native backing | `issued = −value_balance_total ≥ 0`. `turnstile_deposit_total = issued + fee_burn_total + withdraw_total`. Checked arithmetic rejects overflow. | `crates/node/src/orchard_state_application.rs:2437-2445`, `crates/node/src/shielded_batch_actions.rs:2619-2641` |
| Native deposit budget | Cumulative deposits cannot exceed migration plus deposit events targeting this pool. Apply includes the pending deposit exactly once. The general turnstile summary reports totals across events. | `crates/node/src/orchard_state_application.rs:140-186`, `crates/node/src/orchard_state_application.rs:2404-2435`, `crates/node/src/shielded_batch_actions.rs:2642-2653`, `crates/privacy/src/lib.rs:361-387` |
| Issued assets | Sorted unique IDs, each with `live_total = ingress_total − egress_total ≥ 0`. A debit beyond that asset's balance fails even if another asset has surplus. | `crates/types/src/shielded_bridge_governance.rs:483-488`, `crates/node/src/orchard_state_application.rs:1407-1451`, `crates/node/src/shielded_batch_actions.rs:2566-2617` |
| Public boundary | Native ingress identifies a funder, exits identify recipients, and both disclose amounts. Asset ingress openings expose recipient points and nullifier inputs except `nk`. Anyone with `nk` can derive the spend marker. | `crates/types/src/shielded_bridge_governance.rs:548-565`, `crates/types/src/shielded_bridge_governance.rs:607-625`, `crates/privacy_orchard/src/asset_orchard.rs:2426-2454` |
| Swap privacy | The action kind, tag pair, price, epoch, packet hash and accounting points are visible. Known IDs can be retagged for comparison. Hiding leg values gives no guarantee of graph unlinkability. | `crates/privacy_orchard/src/asset_orchard.rs:1061-1102`, `crates/privacy_orchard/src/asset_orchard.rs:2136-2166`, `crates/privacy_orchard/src/asset_orchard.rs:2261-2277` |

### What remains visible after a swap

An observer can compare a public burn with the ingress leaf by recomputing
the commitment from the disclosed opening. Encrypting the output does not
hide that association. The opening alone lacks `nk`. A party with the
matching nullifier key can also test whether the spend marker has appeared.
Each swap participant knows its own spend and the agreed receipt. The
ledger exposes the price claim and ordered public fields in both versions.
Split proving keeps local witnesses with their owners without removing
any of these observations. A balance check cannot establish anonymity
against a party that knows the original trade terms.

## Intentional Divergences vs Literature

| Reference | Post Fiat decision | Benefit and cost |
| --- | --- | --- |
| [Zerocash, 2014/349](https://eprint.iacr.org/2014/349.pdf) | Replace the pairing-based SNARK setup with transparent Halo2 IPA parameters. Retain public turnstiles and nullifier checks. | Removes ceremony risk. Native proof size grows with Action count. Ledger indistinguishability must account for the public flows above. `third_party/halo2_proofs/src/poly/commitment.rs:38-108`, `orchard-0.14.0/src/lib.rs:111-118` |
| [Halo, 2019/1021](https://eprint.iacr.org/2019/1021) | Use non-recursive Halo2 and verify each proof directly. A native bundle can cover several Actions. | Keeps recursive state and accumulator semantics out of consensus. Replay still pays for individual proofs. `crates/privacy_orchard/src/verify.rs:1907-1912`, `crates/privacy_orchard/src/asset_orchard_action_builders.rs:329-339` |
| [ZIP 224](https://zips.z.cash/zip-0224) | Reuse upstream native Orchard, adding chain-specific authorization and bound public funding. AssetOrchard uses a typed commitment, Poseidon nullifier and fixed-shape conservation. | Binds local settlement terms and checks a whole-note swap with one full proof or two leg proofs. Distinct public shapes and new relations require independent review. `crates/privacy_orchard/src/verify.rs:1915-1949`, `crates/privacy_orchard/src/asset_orchard_circuit.rs:1101-1115` |
| [Draft ZIP 226](https://zips.z.cash/zip-0226) | The draft specifies shielded transfers and burns of custom assets. Issuance is separate. Post Fiat supports bidirectional issued-balance settlement, governed pricing, eligibility and disclosure rules. | Institutions can reconcile issued balances and enforce exit terms. This exposes policy and pricing metadata and constrains eligible movements. `crates/execution/src/issued_asset_ledger_helpers.rs:810-846`, `crates/node/src/execution_actions.rs:6512-6549`, `crates/node/src/orchard_state_application.rs:1932-1992` |

**Post-quantum boundary.** Orchard remains classical and depends on discrete-log security. The
separate `pq-privacy` path uses PFSH02, `pq_payment_v1`, the `PFT-PQ-SHIELDED-POOL-V1`
identifier, distinct state and Binius verification. The native domain rejects that pool ID. This
separation permits independent post-quantum work. It gives existing Orchard notes no automatic
conversion, retroactive confidentiality or quantum-resistant spending guarantee. `crates/types/src/pq_payment.rs:23`, `crates/types/src/shielded_bridge_governance.rs:350-360`,
`crates/types/src/shielded_bridge_governance.rs:789-792`, `crates/node/src/orchard_policy_actions.rs:3395-3409`, `crates/node/src/consensus_artifacts.rs:2064-2083`,
`crates/node/src/pq_pool_state.rs:1-42`, `crates/privacy_binius/src/lib.rs:72-134`.

## Test and soundness evidence

These are source-defined checks, independent of any particular test run. An ignored release test
requires explicit execution.

| Coverage | Evidence and limit |
| --- | --- |
| Funding and delivery | Native substitution, asset re-pairing, replay and height boundary in `crates/node/src/tests/orchard_deposit_binding_tests.rs:76-445`. Standalone refusal and delivery gate in `crates/execution/src/orchard_deposit_binding_execution_tests.rs:29-181`. |
| Cross-language encoding | Null and populated opening digests in `crates/types/src/tests.rs:4966-5003` and `wallet-proxy/test_navswap_adapter.js:4907-4953`. Missing status and digest checks in `wallet-proxy/test_navswap_adapter.js:5200-5258` and `wallet-web/src/lib/shielded-navswap.test.js:1268-1381`. |
| Activation and policy | Ingress opening, disclosed exit policy and balance underflow in `crates/node/src/tests/asset_orchard_ingress_binding_tests.rs:305`, `crates/node/src/tests/asset_orchard_ingress_binding_tests.rs:905` and `crates/node/src/tests/asset_orchard_ingress_binding_tests.rs:1758`. |
| Commitment and disclosure | Recovery, wrong-key or changed ciphertext cases and pinned bytes in `crates/privacy_orchard/src/asset_orchard_note_encryption.rs:322-432`. Governed exit checks in `crates/node/src/tests/asset_orchard_egress_policy_tests.rs:107-189`. |
| Constraint review | Range, decomposition, pricing and Sinsemilla tests in `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:186`, `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:434`, `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:616`, `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:880` and `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:1038`. |
| Full-shape constraints | Canonicity, fixed fee and padding, encoded points, output rho and negative exit witnesses in `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:1290`, `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:1370`, `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:2729` and `crates/privacy_orchard/src/asset_orchard_soundness_review_tests.rs:2934`. |
| Swap | Eight differential Poseidon vectors, split-selector rejection and altered commitments, nullifiers, paths and keys in `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:815-854`, `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:1044-1072` and `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:1321-1566`. |
| Split v1 | `split_swap_authorizes_each_receipt_and_rejects_reordered_signatures` in `asset_orchard_circuit_tests.rs` exercises two proofs, a changed prefix, a wrong receipt seed, reversed signatures and both cutover settings. The separate `split_swap_pinned_assemblies` key generation test is release-only and ignored by default. |
| Real proofs | Core proof mutation in `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:1568-1599`. Full swap, issue and redeem are explicitly ignored in ordinary runs at `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:1852-1972`, `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:288-290` and `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:359-361`. |
| Keys | Pin and replay identity tests in `crates/privacy_orchard/src/asset_orchard_circuit_tests.rs:2189-2360`. `scripts/verify-orchard-vks:47-81` separates pin checks from release keygen and byte comparison. |

## Out of Scope for Testnet-1 / Pre-Mainnet Gates

**External assurance remains open.** The [P13 audit scope](../security/orchard-h-action-binding-audit-scope.md) requests independent review and names
the earlier v4 swap. A current review must identify the actual generation and pins. The checks
above establish no audit verdict. `docs/security/orchard-h-action-binding-audit-scope.md:3-27`, `docs/security/orchard-h-action-binding-audit-scope.md:52-77`,
`docs/security/orchard-h-action-binding-audit-scope.md:143-161`.

**Pre-Mainnet gates.** Native Orchard supports variable arity. AssetOrchard
swaps still exchange two whole notes. General variable-arity issued-asset
change, hiding ingress proofs and in-circuit per-asset accounting points
require separate constraints and reviewed pins. The split proof pair also
requires independent review and release qualification before deployment.

### Pre-Mainnet Security Gates

| Open question | Evidence needed before relying on the claim |
| --- | --- |
| Does action binding compose? | Independent, attested review of the fixed permutation, openings, accounting labels, proof and signature preimages, exits and multi-action replay. Include altered-field and cross-version vectors. |
| Which decentralized anonymous payment (DAP) properties hold? | Specify public leakage and prove ledger indistinguishability, transaction non-malleability and balance for these exact transitions. Include governed issuance and both public boundaries. |
| Can validators sustain the workload? | Measure occupied rows, proof and wire bytes, cold and warm verification and worst-case mixed batches. Timing collectors supply instrumentation only. `crates/privacy_orchard/src/timing.rs:1-44`, `crates/privacy_orchard/src/timing.rs:98-127`. |
| Are dependencies reproducible? | Review the pinned-assembly patch, regenerate keys and replay affected history before changing the verifier. Any upstream consolidation needs equivalent evidence. `third_party/halo2_proofs/src/plonk/keygen.rs:293-330`. |

Cross-proof batching, recursive aggregation and incremental verification remain scaling options.
No throughput or security claim here assumes them. A migration to post-quantum custody would
separately need a conservation argument and a disclosure policy for the movement between pools.

## What an auditor can reconstruct

The validator sees an authorized statement and public effects. A wallet may
know more than the validator. Treat those as separate evidence sources.

| Observation | Supported conclusion | Inference to avoid |
| --- | --- | --- |
| A native authorized bundle passes `verify_authorized_bundle` in `crates/privacy_orchard/src/verify.rs` | The bundle passes that verification path. Application still checks state and funding in `crates/node/src/orchard_state_application.rs`. | A valid bundle does not guarantee a fresh nullifier, a funded deposit or outgoing recovery by an auditor. |
| An asset ingress passes after the binding gate | The opening binds the admitted commitment. Compare both heights in `crates/node/src/tests/asset_orchard_ingress_binding_tests.rs` · `asset_orchard_ingress_v2_binding_enforced_after_activation_and_replays_before`. | Historical acceptance does not imply the later check. Publishing the opening gives up hiding at entry. |
| Asset swap accounting balances | `validate_accounting_records` in `crates/privacy_orchard/src/asset_orchard.rs` checks lengths, output correspondence and point sums. `validate_asset_orchard_accounting_record` in `crates/node/src/orchard_state_application.rs` checks format and point parsing. | New inputs omit leaf labels. Historical labels cannot prove which leaf was spent. |
| The per-asset counter is sufficient | `debit_asset_orchard_balance` checks the selected asset. See `debit_asset_orchard_balance_enforces_per_asset_accounting_and_underflow` in the same ingress test file. | This check gives no global bound on the work to verify a block of proofs. |

A holder of `AssetOrchardViewingKey` can audit matching v2 receipts and recover outgoing
ciphertexts. Reconcile them with accepted actions, public withdrawals and turnstile changes.
Neither ciphertext recovery nor a balanced accounting record proves settlement. Two-party proving
is implemented in the Rust library. Independent qualification of those
circuits remains open. Simultaneous pool operation and historical privacy
migration remain **SPEC ONLY / NOT YET IMPLEMENTED**.

## Appendix: Academic Literature & Standards

The entries retain the reference list’s bylines and dates. The current ZIP 226 header lists Vivek Arte among the owners.

1. [ZIP 224: Orchard Shielded Protocol](https://zips.z.cash/zip-0224) — Daira Hopwood, Jack Grigg, Sean Bowe, Kris Nuttycombe, Ying Tong Lai (2022).
2. [ZIP 226: Transfer and Burn of Zcash Shielded Assets](https://zips.z.cash/zip-0226) — Pablo Kogan, Vive Arteaga, Daira-Emma Hopwood, Jack Grigg (2023).
3. [Recursive Proof Composition without a Trusted Setup (Halo)](https://eprint.iacr.org/2019/1021) — Sean Bowe, Jack Grigg, Daira Hopwood (2019).
4. [Zerocash: Decentralized Anonymous Payments from Bitcoin](https://eprint.iacr.org/2014/349) — Eli Ben-Sasson, Alessandro Chiesa, Christina Garman, Matthew Green, Ian Miers, Eran Tromer, Madars Virza (2014).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Orchard separates spending, viewing and note recovery capabilities. | Native bundles use the Orchard verifier. AssetOrchard v2 separates reporting from signing. | `crates/privacy_orchard/src/verify.rs` · `verify_authorized_bundle` and `crates/privacy_orchard/src/asset_orchard.rs` · `AssetOrchardWalletNote` | An asset note seed is unsuitable as a reporting credential. Native and asset actions share a pool slot. |
| 2. Shielded asset transfers and burns need asset-specific conservation. | Asset swaps check accounting commitments. Egress debits the selected balance. | `crates/node/src/orchard_state_application.rs` · `validate_asset_orchard_swap_accounting`, `debit_asset_orchard_balance` | Native split and merge support does not change issued-asset swap or exit arity. |
| 3. Recursive composition verifies earlier proofs within a new proof. | Separate proofs use pinned circuit generations and individual verification. | `crates/privacy_orchard/src/asset_orchard_circuit.rs` · `ASSET_ORCHARD_SWAP_V1_K`, `ASSET_ORCHARD_PRIVATE_EGRESS_V1_K`, `verify_proof` | Both parameters are 15. Block weights limit work without recursive amortization. |
| 4. A spend proves membership and enforces freshness without revealing its source note. | State checks anchors and nullifiers. New input records omit leaf labels. | `crates/node/src/orchard_state_application.rs` · `apply_verified_asset_orchard_swap_action_to_state` and `crates/privacy_orchard/src/asset_orchard.rs` · `asset_orchard_swap_accounting_records` | Historical labels, entry openings and public policy metadata limit unlinkability. No general private-payment security theorem follows. |
