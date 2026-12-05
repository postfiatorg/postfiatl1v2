# Orchard reference wallet and service requirements

This is the wallet companion to the [Orchard payment specification](orchard-private-payments-v1.md). The [common encodings](orchard-private-payments-v1.md#common-encodings) define canonical field and scalar hashing. Consensus verifies the commitment, proof and ciphertext binding. The following format governs construction and recovery in the reference wallet.

This section defines the reference wallet’s interoperable note record and ciphertext. Consensus treats the encrypted output as opaque bytes: it enforces the 4,096-byte limit and binds those bytes through the applicable hashes and signatures, but it does not enforce this wallet envelope, decryptability, seed derivation, or recipient custody.

### Seed-derived note material

The reference wallet accepts a 32-byte seed encoded as 64 lowercase hexadecimal characters. Define:

```text
derive_bytes(label, seed) =
    first_32_bytes(
        SHA3-512(
            ASCII("postfiat.asset_orchard.derive_bytes.v1") ||
            L(ASCII(label)) ||
            L(seed)
        )
    )
```

Use the base-field hash described under “Pool domain”. For a scalar use the same counter with the raw domain `postfiat.hash_to_pallas_scalar.v1`. Take the first canonical little-endian Pallas scalar that is nonzero. Derive fields in this order:

```text
diversifier = first_11_bytes(
    derive_bytes("postfiat.asset_orchard.wallet_note.diversifier.v1", seed)
)

rseed = derive_bytes(
    "postfiat.asset_orchard.wallet_note.rseed.v1",
    seed
)

rho = HashToPallasBase(
    "postfiat.asset_orchard.wallet_note.rho.v1",
    seed
)

nk = HashToPallasBase(
    "postfiat.asset_orchard.wallet_note.nk.v1",
    seed
)

rivk = HashToPallasScalar(
    "postfiat.asset_orchard.wallet_note.rivk.v1",
    seed
)

spend_auth_sk = HashToPallasScalar(
    "postfiat.asset_orchard.wallet_note.spend_auth_sk.v1",
    seed
)

ak = RedPallasSpendAuthVerificationKey(spend_auth_sk)

g_d = PallasPoint::hash_to_curve(
    "postfiat.asset_orchard.wallet_note.g_d.v1"
)(seed)

ivk = CommitIvk(ak, nk, rivk)
pk_d = [ivk]g_d

psi = HashToPallasBase(
    "postfiat.asset_orchard.rseed.psi.v1",
    rseed || field_enc(rho)
)

rcm = HashToPallasScalar(
    "postfiat.asset_orchard.rseed.rcm.v1",
    rseed || field_enc(rho)
)
```

An action-defined output may replace the default `rho` with the protocol-derived value, including the swap output value defined by R9; all dependent fields and the commitment are then recomputed with that `rho`.

### Plaintext record

The plaintext is compact UTF-8 JSON produced in declaration order, without insignificant whitespace. The top-level field order is:

```text
schema
pool_id
pool_domain
asset_id
value
output_commitment
note
nk
rivk
spend_auth_signing_key
rseed
```

The nested `note` field order is:

```text
diversifier
g_d
pk_d
asset_tag_lo
asset_tag_hi
value
rho
psi
rcm
```

The fixed values are:

```text
schema  = "postfiat-asset-orchard-wallet-note-v1"
pool_id = "asset-orchard-v1"
```

`pool_domain`, `output_commitment`, `rho`, and `psi` use canonical field encodings; `g_d` and `pk_d` use canonical compressed nonidentity Pallas-point encodings; `diversifier`, `rivk`, `spend_auth_signing_key`, `rseed`, and `rcm` use their canonical lowercase-hex serde forms; and `asset_tag_lo` and `asset_tag_hi` use the wallet’s fixed lowercase hexadecimal `u128` serializer. `value` is a JSON unsigned integer. Secret wrapper types serialize their contained value and do not add another record layer.

### Encryption and wire envelope

Generate a fresh nonzero Pallas scalar `esk`, then compute:

```text
epk    = [esk]g_d
shared = [esk]pk_d
```

Encode `epk`, `pk_d`, and `shared` as their canonical 32-byte compressed Pallas encodings. Let `output_commitment_text` be the canonical lowercase hexadecimal commitment string used by the wallet record. The exact context encoding is:

```text
hash_context =
    u32_le(byte_length(UTF8(chain_id))) ||
    UTF8(chain_id) ||
    raw_genesis32 ||
    u32_le(protocol_version) ||
    u32_le(byte_length(UTF8(output_commitment_text))) ||
    UTF8(output_commitment_text) ||
    epk_bytes
```

Derive the 32-byte key as:

```text
key = SHA3-256(
    ASCII("postfiat.asset_orchard.note_encryption.kdf.v1") ||
    hash_context ||
    pk_d_bytes ||
    shared_bytes
)
```

The associated data is:

```text
aad =
    ASCII("postfiat.asset_orchard.note_encryption.aad.v1") ||
    hash_context
```

Choose a fresh 12-byte nonce and encrypt the compact JSON plaintext with ChaCha20-Poly1305 using `key`, `nonce`, and `aad`. The encoded output is exactly:

```text
ASCII("PFAOENC1") ||        # 8 bytes
epk_bytes ||                # 32 bytes
nonce ||                    # 12 bytes
ciphertext_and_tag          # plaintext length plus 16-byte tag
```

A reference-wallet decoder MUST authenticate before parsing, validate the decoded note against the local pool domain, require its commitment to equal the expected chain commitment, rebuild the note from the scanning seed and decoded `rho`, and accept it only if the complete rebuilt wallet record matches.

In the checked encryption fixture the SHA3-256 digest of the entire envelope is `1df41ba0f38a66decb84814ec9c29f3088976b6a2f4b258693bf2c2df4d5c4d7`. The test also decrypts the envelope and matches its output commitment. [Encoding and round-trip fixture](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/privacy_orchard/src/asset_orchard_note_encryption.rs#L395)

## Client and service procedures

These procedures specify the reference implementation. Each rule has the same identifier in the [payment specification](orchard-private-payments-v1.md#governance-clients-and-rpc).

<a id="rule-r29"></a>

**R29. Fresh deposit material.** *Deposit builder.* Without an explicit seed, generate a fresh note seed. Omit the opening while `H` is unset. Once `H` is known, include it even before cutover; consensus accepts it there only if valid. Preserve the original burn and note when retrying the same deposit.

[`orchard_policy_actions.rs:1051,3606`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/orchard_policy_actions.rs#L1051) · [`orchard_ingress_binding_v1_rollout_decoupling_admission_window_replay_and_seed_freshness`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_ingress_binding_tests.rs#L1968)


**Client state.** A reservation stores the exact action bytes under an intent ID before dispatch. A receipt reports what a node knows about that intent. A prepared batch is the attempt-specific file saved by the builder. A certified batch is the batch identified by its commitment record and certificate. The wallet uses that batch ID to recover the matching prepared file. The builder's success response alone cannot identify the final output.

The wallet reads the committed tip and schedule from its configured chain-status RPC. The local prover reports **readiness** for the next block. A **final Orchard code** below means a source has finished checking those bytes and returned one of R34's three named codes.

<a id="rule-r31"></a>

**R31. Boundary reporting and key readiness.** *Node and prover.* Status reports activation at the committed tip; readiness reports rules and generations for the next block. Status must agree with direct store state, using the store when an older summary omits `S`. A prover may prebuild new keys while serving old keys and must retire old keys at cutover.

[`rpc_read_summary.rs:254`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_read_summary.rs#L254) · [`asset_orchard_local_service.rs:654`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L654) · [`rpc_read_summary_commit_tests.rs:654,711`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/rpc_read_summary_commit_tests.rs#L654) · [`asset_orchard_sound_circuits_cutover_tests.rs:1510`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L1510)

<a id="rule-r32"></a>

**R32. Batch assembly and retry.** *Batch builder.* Select H and S for the intended block. Check every outer proof ID and each primary output-validity ID before accepting a prepared batch. Both batch builders apply these checks.

| Builder observes | Required action |
| --- | --- |
| The next block requires an opening missing from a prepared deposit | Recover it from the retained original note. Keep the original burn, attach the opening and recompute the batch ID. |
| A cached primary proof names a generation that the intended block will refuse | Reject the cached response. Rebuild for that height and preserve the note files from the earlier attempt. |
| A swap attempt appears stale | Check whether the reserved swap was included. If inclusion is unresolved, keep the attempt pending. If confirmed absent, finalize it with `accepted: false` and use a new request ID. [Builder response](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L1885) |

[`shielded_batch_actions.rs:271,337`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/shielded_batch_actions.rs#L271) · [`asset_orchard_local_service.rs:1546`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/asset_orchard_local_service.rs#L1546) · [`asset_orchard_sound_circuits_cutover_tests.rs:372`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/tests/asset_orchard_sound_circuits_cutover_tests.rs#L372) · [`pftl_swapd.rs:3888`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3888)

<a id="rule-r33"></a>

**R33. Certified output selection.** *Wallet.* Read the primary output commitments from the certified batch and match them in the local note index for that swap.

| Wallet observes | Required action |
| --- | --- |
| A certified primary output is absent from the index, belongs to another swap or is already discarded | Stop. Do not promote a candidate from an earlier proof response. |
| All certified outputs match | Mark the matching pending output spendable. If the batch also contains private egress, mark it egressed. Discard other candidate outputs for that swap. |
| Recovery after restart | Load the saved prepared batch for the certified batch ID and apply the same checks. |

[`pftl_swapd.rs:855,1063`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L855) · [`pftl_swapd.rs:3441,3446,3451`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/bin/pftl_swapd.rs#L3441)

<a id="rule-r34"></a>

**R34. Gateway preflight and retry.** *Gateway.* Before dispatch, read each source's chain status. Check the opening requirement or circuit generation for its next block. Consensus verifies the contents. The three final Orchard codes are `asset_orchard_legacy_circuit_replay_only`, `asset_orchard_private_egress_legacy_circuit_replay_only` and `asset_orchard_ingress_v2_missing_commitment_opening`.

| Gateway observes | Required action |
| --- | --- |
| Fresh action, preflight passes | Send the saved action bytes to that source. |
| Fresh action, every source returns the same final Orchard code | Return HTTP 409 with that code. Conflicting final codes give an unknown state. An unavailable source cannot establish unanimous refusal. |
| Retry, preflight now gives a final code | Query the receipt for the original intent first. A matching existing record supplies that source's state. A failed lookup is inconclusive. |
| Receipt is `pending_unknown` or `abandoned` on that retry | Resubmit the saved bytes so the node can check batches ordered through a peer. A wallet must explicitly resubmit a gateway-abandoned intent before it is queued again. |

[`private-actions.js:240,537`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L240) · [`private-actions.js:551,566,685`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/private-actions.js#L551) (retry) · [`test_private_actions.js`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/test_private_actions.js) · [`shielded-navswap.test.js:385`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385)

<a id="rule-r35"></a>

**R35. Prover readiness.** *Browser and SDK.* Read chain status first. Compute the required generation from the tip plus one and S. Compare it with the local prover's `sound_circuits` record.

| Browser observes | Required action |
| --- | --- |
| Chain status missing or malformed | Return `chain_status_unavailable` and keep readiness false. |
| Prover omits `sound_circuits` | Accept this older form only when chain status says S is unset. Otherwise keep readiness false. |
| Prover reports an error, an incomplete record, a different S, a different next-block generation, or a wrong swap, private-egress or primary circuit ID | Keep readiness false. Different tip heights alone are acceptable when both select the same next-block generation. |
| Schedule and IDs agree | Report ready only if the service also reports ready, is local-only, names its pool and circuit, reports k = 15, and provides parameter and verifying-key hashes. |

The SDK checks a swap JSON file locally before sending its original path.

[`navswap-shielded.js:1110`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-proxy/navswap-shielded.js#L1110) (gateway readiness) · [`shielded-navswap.js:696,701`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.js#L696) (browser readiness) and [`rpc_sdk/src/main.rs:645`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L645) · [`shielded-navswap.test.js:385`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/wallet-web/src/lib/shielded-navswap.test.js#L385) (browser) and [`rpc_sdk/src/main.rs:4285`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/rpc_sdk/src/main.rs#L4285) (SDK)

<a id="rule-r36"></a>

**R36. Dependency and startup checks.** *Build and verifier.* Compare vendored Halo2 inventory and patch against pinned upstream code, including packaged manifest and lockfile. Prewarming is optional: a disabled master switch skips both keys; when enabled, each component switch controls its own key.

[`verify-vendored-halo2:34,60`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/scripts/verify-vendored-halo2#L34) · [`transport_cli.rs:746`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L746) · `test-verify-vendored-halo2`; [`transport_cli.rs:821`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/transport_cli.rs#L821)

<a id="rule-r37"></a>

**R37. RPC permissions.** *RPC service.* Public admission accepts ingress v2, swap and private egress. Disclosed egress and private-primary use the batch executor; remote batch creation requires separate permission. A live validator block loop refuses both `private_action_submit` and `shield_batch_finality`, including local-CLI submissions, and proposes no shielded batch. Enabled receipt reads remain available. Before dispatching a reservation, verify local proposer status.

[`rpc_cli.rs:2618`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/rpc_cli.rs#L2618) · [`private_action_rpc.rs:155,328,387`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L155) · `test-rpc-method-inventory`; [`private_action_rpc.rs:733`](https://github.com/postfiatorg/postfiatl1v2/blob/cd480946c5ea48a96d1ca20aafbcfe77341dc210/crates/node/src/private_action_rpc.rs#L733)

No separate proposer-status regression was identified.
