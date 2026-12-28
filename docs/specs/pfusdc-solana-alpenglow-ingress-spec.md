# PFUSDC ingress from Solana under Alpenglow finality

| Scope | Baseline |
| --- | --- |
| Component | `solana-bridge` · `solana-mainnet-usdc-v1` |
| Source | `db159c4e1ab2c84f4ade3bad07a0671ba6effac1` · 13 December 2026 review |
| Admission | SP1 Groth16 deposit and handoff proofs, governed route and epoch client (`crates/types/src/solana_bridge.rs:1-39`) |
| Recipient | Bridge v3, Option D root accounts, #571 (`9f5dac1f2`) |
| Hardening | Epoch history and finality decoding, #664 (`602cc19d6`) |
| Assurance | Conditional Lean 4 models including #626 (`a731e5a67`) and Wave A verification against `117110071` (§11) |
| Related design | [Refund of an unpayable Solana exit burn](solana-exit-refund-design-20261124.md) |

A deposit becomes eligible for credit when a proof ties a newly written vault
receipt to the executed state of a finalized Solana block. Post Fiat checks
the signing epoch, route, recipient, replay history and backing before credit.
**USDC can reach custody before any PFUSDC is credited.** Losing the witness
can strand that deposit. Section 9 describes the new opt-in ingress exclusion
proof. The deployed exit cancellation mechanism still covers burns only.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:508-523`, `crates/execution/src/solana_bridge.rs:128-242` and `crates/execution/src/nav_vault_asset_execution.rs:8770-8809`.

Source references below use repository paths and inclusive line numbers at
`db159c4e1`. Byte ranges are zero-based, end-exclusive. Integers in the
ingress layouts are unsigned little-endian. `||` and `‖` denote concatenation.
Release gates are operational requirements unless the cited code enforces them.
The safety profile, PoP journals and exclusion verifier below describe source
changes after that baseline. The archived recorder ELFs and verifying keys
do not implement them. Rebuild, review and govern the new keys before use.

## 1. Evidence and deployment scope

**Build evidence.** The SP1 6.3.1 manifest records byte-exact rebuilds of
three deposit binaries and archived recorder binaries. Its proof status is
`elf_and_vkey_derived_no_proof_generated`. Check the active key separately.
See `programs/pfusdc-sol-mainnet-ingress/program-info.json:2-15` and `programs/pfusdc-sol-mainnet-ingress/program-info.json:16-65`.

**Recorded operations in the pinned tree.** The WAN devnet log records a
Solana mainnet re-anchor to epoch 1095 at Post Fiat height 1847, two credits
at 1855 and 1859 and three paid and settled burns at 1891, 1894 and 1896.
The dated status still lists live cancel/refund as untested. These observations
belong to `postfiat-wan-devnet-2`. Its release heights do not activate exits
on `postfiat-testnet-1`.
See `docs/status/chain-state-current.md:279-296`, `docs/status/network-status.md:100-106`, `docs/status/network-status.md:121-137`
and `crates/types/src/solana_exit.rs:17-32`, `crates/types/src/solana_exit.rs:47-53`.

A December 9 handoff lists bridged Solana PFUSDC on a Testnet-1 primary market
route at height 173 (`docs/handoffs/2026-12-09___postfiatchad__navcoins_b24_bmnrc_lean4_gates_zoz_and_devnet_tasknode.md:71-75`).

**Separate Testnet-1 report, outside the baseline.** The December 11 handoff
at `1eb9b780e` reports governance batch 7 at height 1612, six approvals,
route revision 2, Solana mainnet epoch **1111** and anchor slot **479952000**.
It also reports relay health. This handoff is absent from `db159c4e1`.
Treat it as a dated operator report. It does not establish a v3 credit,
current anchor freshness, activation of #664 or a Testnet-1 withdrawal.
See the report at `1eb9b780e:docs/handoffs/2026-12-11___antigravity__fastpay_solbridge_orchard_tasknode_live_to_dravlic.md:21-35`.

## 2. Trust and failure model

The [cross-chain communication SoK](https://eprint.iacr.org/2019/1128)
motivates identifying who supplies each fact and who can block completion.
The classifications below describe this route. They are independent of the
generic simulation labels in `crates/bridge/src/lib.rs:12-17`.
The asset transaction enters execution through
`crates/execution/src/nft_escrow_asset_execution.rs:1864-1915`.

| Party or assumption | Authority and consequence of failure | Boundary |
| --- | --- | --- |
| Post Fiat validator governance, Option A | **Epochal Governance TTP Oracle**. Each governed anchor authenticates an external ranked set, denominator and known keys. A false anchor can authorize false credits. A delayed anchor can stop them. | `ops/sol-live/reanchor-mainnet.py:1-5`, `ops/sol-live/profile.py:164-184` |
| Solana voters and runtime | Correct finality, eager execution and possession-checked vote keys are required. A valid signature over an unexecuted commitment would be insufficient. | `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:3-16`, `solana/pfusdc-recorder/src/lib.rs:24-41` |
| Vault and program authorities | The vault controls receipt writes. A change to its code or mint configuration can invalidate the economic meaning of a receipt. Verify deployed bytes, authority and mint separately. | `solana/deploy/bridge.py:196-216`, `crates/types/src/solana_bridge.rs:140-164` |
| Observer, relay and prover | Supply data and computation. They can delay or withhold a witness. An approved guest key and valid proof are required even for a trusted operator. | `ops/sol-live/mainnet-capture.py:98-156`, `crates/execution/src/solana_bridge.rs:55-95` |
| Post Fiat execution and governance | Select guest keys and enforce accounting. An incorrectly approved program can change the statement accepted under the same proof kind. | `crates/execution/src/nav_sp1_verifier.rs:113-151`, `crates/node/src/execution_actions.rs:3240-3273` |
| Exit reviewers and pause authority | Settlement relies on validator reports of finalized Solana state. The pause authority can stop payouts and cancel proven burns. Token transfer failure can block payment. | `crates/types/src/solana_exit.rs:175-185`, `solana/pfusdc-egress-verifier/src/lib.rs:163-185`, `solana/pfusdc-egress-verifier/src/lib.rs:501-522` |

**Safety is conditional.** A proof cannot repair a false trust root, source safety
failure or compromised vault. A shared RPC can correlate otherwise independent
votes. A stale committee can remain usable if the client stops advancing.

**Liveness and atomicity.** A failed Post Fiat batch rolls back locally.
No transition rolls Solana custody back with it. Proof availability,
a still-admissible signing epoch, an active profile and eventual transaction
inclusion are all necessary. There is no unconditional settlement deadline.
See `crates/execution/src/solana_bridge.rs:30-49`, `crates/execution/src/solana_bridge.rs:109-112` and `solana/pfusdc-vault/src/lib.rs:27-42`.

## 3. Vault, receipt and route identity

The Solana program dispatches initialization, deposit and release. Its
configuration and custody accounts are program-derived addresses (PDAs)
with seeds `config` and `custody`. The configuration controls the SPL account.
See `solana/pfusdc-vault/src/lib.rs:18-42` and `solana/pfusdc-vault/src/lib.rs:96-141`.

| Tag | Required input after the tag | Enforced effect |
| --- | --- | --- |
| 0 | Binding 32, per-deposit limit u64, total limit u64 | Payer and deployment sign, mint is SPL-owned with six decimals, limits satisfy `0 < per ≤ total` (`solana/pfusdc-vault/src/lib.rs:96-118`). |
| 1 | Amount u64, recipient 32, nonce 32 | Exactly 72 bytes. Depositor signs and owns the source token account. Source differs from custody. Mint matches config (`solana/pfusdc-vault/src/lib.rs:27-31`, `solana/pfusdc-vault/src/lib.rs:144-189`). |
| 2 | Amount u64, vault binding 32 | Release through the pinned verifier's signing PDA to the owner's USDC associated token account (`solana/pfusdc-vault/src/lib.rs:31-39`, `solana/pfusdc-egress-verifier/src/vault.rs:19-78`). |

The 96-byte config stores mint, binding, per-deposit limit, total limit,
cumulative deposits and initialization slot, in that order. The deposit slot
must be later. The receipt PDA uses `[b"receipt", nonce]` and must be empty,
system-owned and unfunded. After `transfer_checked` succeeds the program
creates the receipt, writes its fields and increments the counter.
See `solana/pfusdc-vault/src/lib.rs:136-159` and `solana/pfusdc-vault/src/lib.rs:170-228`.

### PFSOLRC2 wire format

| Bytes | Meaning |
| --- | --- |
| `0..8` | ASCII `PFSOLRC2` |
| `8..40` | Route binding |
| `40..72` | Raw 32-byte Post Fiat root-account recipient |
| `72..80` | Positive USDC amount in atoms |
| `80..112` | Nonce |
| `112..144` | Depositor public key |

Writer and parser agree on these offsets in `solana/pfusdc-vault/src/lib.rs:231-245`
and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:309-324`. The dispatch test rejects
the legacy 60-byte argument (`solana/pfusdc-vault/src/lib.rs:251-289`).
A historical launcher still checks `PFSOLRC1` at `ops/sol-live/mainnet-go.py:661-672`.
That launcher cannot serve as evidence of a successful RC2 readback.

The following inputs are hashed in the order shown. Domain strings are
literal bytes. Both identifiers use SHA-256.

~~~text
binding = H("postfiat.pfusdc.solana.route_binding.v1" ||
            chain_id_utf8 || pftl_genesis[48] || route_id_utf8 ||
            solana_genesis[32] || vault_program[32])
deposit_id = H("postfiat.pfusdc.solana.deposit_id.v1" ||
               vault_program[32] || receipt_address[32] || receipt_data[144])
~~~

See `crates/types/src/solana_bridge.rs:84-114`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:34-42` and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:220-222`.
The binding omits the mint. Operators must match the configured mint to the
governed token address. The profile builder selects mainnet USDC at
`ops/sol-live/profile.py:134-146`. Initialization itself checks decimals and
ownership (`solana/pfusdc-vault/src/lib.rs:114-117`).

## 4. Five SP1 guests and the deposit statement

The route builder selects the recursive aggregate key for deposits and a distinct handoff key.
The single deposit guest is an alternative to recursion.
See `programs/pfusdc-sol-mainnet-ingress/Cargo.toml:11-19`, `programs/pfusdc-sol-mainnet-ingress/Cargo.toml:40-66` and `ops/sol-live/profile.py:137-168`.

| Binary | Proof input and output | Entry point |
| --- | --- | --- |
| `pfusdc-sol-ingress-program` | One complete deposit witness produces `PFSOLDP3` or `PFSOLDP4`. | `programs/pfusdc-sol-mainnet-ingress/src/main.rs:5-11` |
| `pfusdc-sol-delta-shard` | One nonempty, strictly increasing run of addresses produces bounds, count, lattice delta and claims. | `programs/pfusdc-sol-mainnet-ingress/src/shard_guest.rs:4-8`, `programs/pfusdc-sol-mainnet-ingress/src/shards.rs:27-67` |
| `pfusdc-sol-deposit-aggregate` | Verifies SP1 child proofs against `LEAF_KEY` and SHA-256 of each journal, then checks the deposit header and merged ranges. Same output ABI as the single guest. | `programs/pfusdc-sol-mainnet-ingress/src/aggregate_guest.rs:7-18`, `programs/pfusdc-sol-mainnet-ingress/src/shards.rs:115-120` |
| `pfusdc-sol-key-table-proof` | PoP-verified keys yield `PFSOLKP2` (archived `PFSOLKP1`). | `programs/pfusdc-sol-mainnet-ingress/src/key_table_guest.rs:5-10`, `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:169-186` |
| `pfusdc-sol-handoff-proof` | Next-epoch ranks, PoPs and signer overlap yield `PFSOLHP3` (archived `PFSOLHP2`). | `programs/pfusdc-sol-mainnet-ingress/src/handoff_guest.rs:5-10`, `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:219-283` |

The aggregate accepts 1–32 length-prefixed journals. It checks vault and
binding, rejects overlapping or reversed ranges and zero counts, sums
the deltas and record counts, decodes each claim and consumes every frame.
Counts must match the header. Hash equality at the bank boundary supplies
the consistency check against committed state.
See `programs/pfusdc-sol-mainnet-ingress/src/shards.rs:69-120` and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:359-380`.

### 4.1 Shreds, block identity and footer

The block witness starts with `slot:u64`, `parent_slot:u64`,
`parent_block_id[32]` and `shred_count:u32` followed by the data shreds
and state witness. `open_block_witness` computes the block ID and requires
the first 32 state bytes to equal the footer bank hash.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:432-447`.

The guest computes the double-Merkle root locally.
`DoubleMerkleMeta` describes the source commitment. The guest consumes
shred bytes and parent fields, without deserializing a struct of that name.

| Stage | Admission rule | Source |
| --- | --- | --- |
| Shape | Nonempty complete sets of 32 data shreds. Each payload is 1,203 bytes. Accept variants `0x96` and `0xb6` with six proof entries. | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:13-22`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:78-82`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:113-121` |
| Header | Match slot, zero-based index, set start and common shred version. Size lies between 88 and the chained-root offset. | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:83-93`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:120-124` |
| Leaf | SHA-256 of `\x00SOLANA_MERKLE_SHREDS_LEAF` followed by `payload[64..proof_at]`, including the chained root. Exclude the leading signature, proof and optional trailing signature. | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:16-20`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:90-101` |
| Join | SHA-256 of `\x01SOLANA_MERKLE_SHREDS_NODE` followed by the first 20 bytes of each child in left/right order. Fold siblings by position. All data shreds in one set must yield the same root. | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:59-61`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:95-101`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:121-124` |
| Parent | Append `SHA256(parent_slot:u64 ‖ parent_block_id[32] ‖ set_count:u32)` as the last leaf, without a shred prefix. | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:73-75`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:132-134` |
| Block ID | Reduce ordered FEC roots and parent with the same join. Duplicate an odd last node at each level. A singleton is its own root. | `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:63-71`, `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:132-135` |

The mask `(flags & 0xc0) == 0xc0` must match exactly the final shred.
`DATA_COMPLETE` (`0x40`) closes a nonempty component. The stream must
end at a boundary. These are concrete shred rules. Alpenglow v1.1
section 1.6 and Definitions 1–4 describe abstract slice flags and padding.
The implementation has no separate `z_t` vector or empty-leaf padding.
Truncation to 160-bit child inputs implies roughly 80-bit generic birthday
collision work for those inputs, distinct from a targeted second preimage.
See `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:85-101` and `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:113-135`.

For `BlockFooterV1` the guest scans components beginning with eight zero
bytes, checks marker version 1 and a bounded u16 body length, skips other
tags and requires exactly one tag 0 footer with version byte 1 and at least
33 body bytes. It takes `body[1..33]` as the bank hash. Padding after the
declared body is allowed. The host separately extracts `block_final_cert`
from a later carrier. The guest verifies the supplied signature independently.
See `programs/pfusdc-sol-mainnet-ingress/src/shreds.rs:137-172`, `tools/pfusdc-sol-capture/src/public.rs:30-47` and `tools/pfusdc-sol-capture/src/public.rs:92-112`.

**Parent switch (Alpenglow DIV-5).** Algorithm 3 can abandon optimistic
slices before a new parent becomes ready. The guest hashes all supplied
shreds and scans all resulting components. It does not reset at a switch
or discard pre-switch slices for execution. It never replays transactions.
A unique parsed footer alone cannot establish equivalence to that rule.
Require a replay comparison on a switched first slot before relying on it.

### 4.2 Executed state and receipt selection

**Eager Execution is a soundness invariant** (Alpenglow section 3.2, DIV-6).
Finality must authenticate the result of executing the deposit block,
including its own footer bank hash. A descendant must commit to that same
executed history. If Solana activates asynchronous or lazy execution that
allows votes before execution validation, governance **must halt ingress**
before the change. Resume only after verifying a commitment that actually
attests execution. This is a mandatory operational circuit breaker. The
guest has no execution-mode detector (`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:432-446`,
`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:508-523`).

The bank and its parent each supply a preimage. The guest checks the
current opening against the footer and the parent opening against the
current preimage's `parent_bank_hash`. These are separate from the
`parent_block_id` in the shred tree. The anchor stores an epoch set and
slot floor, without a canonical parent bank hash. The bank function has
no extra hard-fork hash step.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:157-173`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:365-379`
and `crates/types/src/solana_bridge.rs:18-39`.

~~~text
bank = SHA256(SHA256(parent_bank_hash || signature_count:u64 || last_blockhash)
              || accounts_lt_hash)
lt_after = lt_before - Σ account_lt_hash(address, old)
                     + Σ account_lt_hash(address, new)     (mod 2^16 per lane)
~~~

Each lattice value has 1,024 u16 lanes. A zero-lamport account contributes
zero. Otherwise BLAKE3 XOF emits 2,048 bytes over lamports, data, executable
byte, owner and address. Account data is length-prefixed and limited to
10 MiB. Executable must be 0 or 1. The direct verifier rejects duplicate
addresses and trailing bytes.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:32-42`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:64-128`,
`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:132-155`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:246-260` and
`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:338-356`.

**Why a whole-block delta?** The bank opening exposes a sum. It supplies
no per-account Merkle path. A single receipt or transaction inclusion
cannot establish the change in that sum. Both deposit strategies check
the net effect of the changed accounts under the lattice-hash binding
assumption. Equality alone cannot enumerate unchanged accounts or establish
that an off-chain archive contains every intermediate write.

A claim requires old lamports zero, new lamports positive, vault ownership
and receipt magic. An executable claim, wrong length, wrong binding or
zero amount fails. Other accounts still contribute to the delta.
The guest relies on the vault to enforce the transfer and nonce PDA.
The deposit path requires at least one receipt. Native capture inspection
can accept none.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:267-285`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:297-324`,
`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:498-506` and `programs/pfusdc-sol-mainnet-ingress/src/shards.rs:15-24`.

## 5. Certificate acceptance and safety

### 5.1 Signing target and ancestry

Let `B` be the deposit block reconstructed from shreds and `C` the block
whose finality is proved. A direct witness uses `C = B`. For ancestor
finalization (Alpenglow Definition 14, DIV-2) marker 2 precedes the
finality kind. After the aggregates come the tip slot, link count and
links from tip to deposit. Marker 2 is specific to the deposit reader.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:508-523` and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:550-569`.

Each of 1–256 links (`MAX_LINKS`) supplies a strictly earlier parent slot, parent ID,
a count of 1–1,024 FEC sets (`MAX_FEC_SETS`) and their roots. Rebuild the child root using
the parent leaf. The first root defines the certified tip ID. Each next
root must match the preceding link's parent ID. The endpoint must equal
both the slot and ID of `B`. The certificate covers `C` using the deposit
block's shred version. Intermediate blocks need no separate certificate.
See `programs/pfusdc-sol-mainnet-ingress/src/ancestry.rs:4-46` and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:514-523`.

A block recovered after fallback voting can therefore be credited through
a certified descendant. This requires an available path within the link,
epoch and capture limits. A fallback vote alone never proves finality.

### 5.2 Ranked stake, messages and signatures

The witness begins with total stake u128, count u32 and ordered rows of
48-byte compressed BLS keys and u64 stakes. `ValidatorSet::new` accepts
1–2,000 entries, each positive, with sum at most the denominator.
Its hash is SHA-256 of `postfiat.pfusdc.solana.validator_set.v1` followed
by those exact fields. Both guest constructors reject a repeated key at
any rank and require descending stake, breaking ties by ascending compressed
key bytes. Reordering a submitted witness would change the bitmap meaning.
See `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:24-33`, `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:68-92`
and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:526-542`.

| Witness kind | Required signatures in witness order | Journal byte 56 |
| --- | --- | --- |
| 0 · `FinalizeFast` | One notarization on `C` with at least 80% of total stake | 1 |
| 1 · `Notarize` plus `Finalize` | At least 60% notarizing `C`, then at least 60% finalizing its slot | 0 |

The verifier rounds each stake threshold upward independently. Notarization
signs tag 1, slot u64, block ID and shred version u16 (43 bytes).
Finalization signs tag 2, slot and shred version (11 bytes). A bare
`Finalize(slot)` cannot identify a block. No other finality kind is accepted.
See `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:101-119`, `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:174-204`,
`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:559-569` and `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:466-481`.

Each aggregate carries a 192-byte uncompressed G2 signature, u16 bitmap
length and bitmap. The bitmap must start with version 0 (base 2), then a
u16 bit count no larger than the list and exactly the required bytes,
least significant bit first. Reject set padding bits and empty selections.
**Notar-Fallback is excluded**, including as the slow-path partner.
There is no base-3 decoder or fallback payload in the pairing check.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:544-548`, `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:121-140` and `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:188-203`.

BLS12-381 verification sums the selected G1 points and stakes. It rejects
identity signers, identity aggregate key and identity signature. It checks
`e(sum_pk, H(message)) · e(-G1, signature) = 1` with the hash-to-curve domain
`BLS_SIG_BLS12381G2_XMD:SHA-256_SSWU_RO_POP_`.
See `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:24-28` and `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs:149-172`.
The checked decoders enforce subgroup membership. The dependency pinned at
`programs/pfusdc-sol-mainnet-ingress/Cargo.lock:87-90` implements these checks
in [G1 compressed decoding](https://github.com/sp1-patches/bls12_381/blob/7726731d983f4fed29770fc5d328e8d9638768ed/src/g1.rs#L337-L342)
and [G2 uncompressed decoding](https://github.com/sp1-patches/bls12_381/blob/7726731d983f4fed29770fc5d328e8d9638768ed/src/g2.rs#L320-L323).

**Governed anchor witnesses.** The signed `solana.safety` contains exactly
one nonempty witness, encoded as 1–2,000 lowercase hex rows in bitmap order.
Both formats require the same cumulative, rolling and window limits (§8).
At admission, `crates/execution/src/solana_bridge.rs::verify_solana_anchor`
checks distinct keys, positive stakes and canonical rank order. It opens
`validator_set_hash` with the ranked keys, stakes and governed denominator,
and `known_key_table_hash` with the same keys sorted by compressed bytes.

- **Explicit proof of possession (PoP).** Every genesis accepts
  `ranked_pop_hex`. Each 152-byte row contains a compressed G1 key (48),
  little-endian stake (8) and compressed G2 proof (96).
  `certificate::verify_possessions` checks subgroup membership, rejects
  identities and verifies `e(pk, H(pk)) = e(G1, proof)` for every key under
  the [IETF PoP domain](https://www.ietf.org/archive/id/draft-irtf-cfrg-bls-signature-06.html)
  `BLS_POP_BLS12381G2_XMD:SHA-256_SSWU_RO_POP_`. A failed proof rejects
  the anchor even on Mainnet. Omitting the empty `ranked_keys_hex` field
  preserves the existing signed profile bytes.
- **Solana Mainnet registration.** Only source genesis
  `45296998a6f8e2a784db5d9f95e18fc23f70441a1039446801089879b08c7ef0`
  permits `ranked_keys_hex`. Each 56-byte row contains the compressed G1
  key and little-endian stake. The stakes must sum exactly to `total_stake`.
  `certificate::valid_pubkey` checks every key for prime-order subgroup
  membership and rejects the identity. The canonical profile includes
  `ranked_pop_hex` as an empty string in this mode.

Solana's Vote program verifies a vote-account-bound PoP during registration
([SIMD-0387](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0387-bls-pubkey-management-in-vote-account.md)).
[VoteStateV4](https://github.com/solana-foundation/solana-improvement-documents/blob/main/proposals/0185-vote-account-v4.md)
retains the compressed key but omits the 96-byte proof. Governance must
authenticate the registered keys and epoch stakes against Mainnet (§7.2).
A subgroup check and two matching hashes alone cannot establish registration
or possession. This alternative applies only to governed anchors. The
key-table and handoff guests still require their own PoPs.

**Why BLS inside SP1?** It binds the rank selection, signed block and
state delta in one statement. Post Fiat checks a bounded Groth16 proof
for each deposit. Explicit PoP pairings run once at governed anchor admission.
This shifts work to the prover and makes guest provenance a governance
responsibility (`crates/execution/src/solana_bridge.rs:55-95`,
`crates/execution/src/nav_sp1_verifier.rs:113-151`).

### 5.3 What the thresholds protect

[Alpenglow v1.1](https://github.com/rogerANZA/Alpenglow-White-Paper/blob/main/Alpenglow-v1.1.pdf)
sections 1.2 and 2.9 give the **5f+1** model. For the single-epoch safety argument
assume a static adversary with **less than 20% Byzantine stake**. Under the
paper's honest voting constraints, the relevant intersections with a
conflicting 60% skip or fallback certificate explain the difference (Lemmas 21 and 26, DIV-3).

| Finality evidence | Minimum intersection | Interpretation |
| --- | --- | --- |
| Slow, 60% plus 60% | `60 + 60 − 100 = 20%` | Below 20% Byzantine stake, an incompatible quorum would need an honest violator. |
| Fast, 80% | `80 + 60 − 100 = 40%` | Below 40% Byzantine stake for this particular conflict with fast finalization. |

The 40% intersection does not extend the whole protocol's safety theorem
or protect historical keys after unbonding. Since either path admits the
same amounts, the route inherits the weaker bound. There is no value-based
fast-only rule in `crates/execution/src/solana_bridge.rs:128-226` or
`crates/execution/src/solana_bridge.rs:235-280`.

## 6. Journal and Post Fiat admission

| Bytes | Authenticated deposit public values |
| --- | --- |
| `0..8` | Direct `PFSOLDP3` or descendant `PFSOLDP4` for root recipients. Legacy `PFSOLDP1` and `PFSOLDP2` respectively. |
| `8..56` | Validator-set hash 32, total stake u128 |
| `56..65` | `fast_finality` u8, deposit slot u64 |
| `65..99` | Deposit block ID 32, shred version u16 |
| `99..163` | Bank hash 32, parent bank hash 32 |
| `163..227` | Vault program 32, route binding 32 |
| `227..235` | Changed-account count u32, receipt count u32 |
| Rows | Deposit ID 32, receipt address 32, recipient 32 or 20, amount u64, nonce 32, depositor 32 |
| Tail | Descendant journals only, certificate slot u64 strictly greater than the deposit slot |

The fixed header is 235 bytes. Require a positive count no larger than
the changed-account count and precisely that many 168-byte root or
156-byte legacy rows. Direct proofs use the deposit slot as certificate
slot. The signed descendant ID stays inside the proof.
See `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:198-216`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:394-402`,
`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:466-481` and `crates/types/src/solana_bridge.rs:190-307`.

**#664 preserves the flag in decoded public values.** Byte 56 must be 0
or 1 regardless of activation height. `SolanaDepositEvidence` stores the
deposit slot and ID fields but omits the certificate slot and fast flag.
Retain the verified journal for later finality analysis.
See `crates/types/src/solana_bridge.rs:177-205`, `crates/types/src/solana_bridge.rs:217-220`,
`crates/types/src/solana_bridge.rs:285-306` and `crates/types/src/account_owned_asset_types.rs:2087-2096`.

### Admission order

1. Require transaction kind `solana_bridge_proof_v1`. Resolve the profile,
   reject supersession, enforce `activation_height ≤ height < expires_at_height`
   and match its hash. Select `sp1-solana-alpenglow-finality-v1` or
   `sp1-solana-alpenglow-handoff-v1` and the corresponding key.
   See `crates/execution/src/nft_escrow_asset_execution.rs:1901-1915`,
   `crates/types/src/solana_bridge.rs:1-4` and `crates/execution/src/solana_bridge.rs:17-70`.
2. Verify nonempty, bounded proof and journal before either transition.
   The profile builder supplies 4,096 and 16,384 byte limits respectively.
   These are profile values. The latter fits at most 96 v3 receipts even
   with an 8-byte tail. See `ops/sol-live/profile.py:148-164`,
   `crates/execution/src/solana_bridge.rs:71-106` and `crates/execution/src/nav_sp1_verifier.rs:122-151`.
3. For deposits, require root format iff `genesis.root_account_hash` is set.
   The decoder renders `pf` plus 64 lowercase hex digits for Option D.
   Canonical syntax does not prove recipient control.
   See `crates/types/src/root_accounts/address.rs:44-54`, `crates/types/src/solana_bridge.rs:255-284`
   and `crates/execution/src/solana_bridge.rs:128-142`.
4. Derive the signing epoch as in section 7. Compare set hash and total
   stake. Recompute the binding, compare both bindings and shred version,
   then check every recipient, vault and slot. Reject duplicate deposit IDs
   within the batch and across stored Solana receipts and permanent exclusions.
   Check ingress expiry and both issuance caps before any credit.
   See `crates/execution/src/solana_bridge.rs:143-226`.
5. Apply the entire receipt batch on the transaction's scratch ledger.
   Issuer credit fails. With the asset gate enabled, an eligible credit
   reaches a trustline, a hold decision records a bridge hold, and
   return-only or rejected movements fail.
   See `crates/execution/src/solana_bridge.rs:109-112` and `crates/execution/src/solana_bridge.rs:268-366`.

## 7. Epoch authentication and expiry

### 7.1 Which epoch signs? (Alpenglow DIV-1)

`SolanaRoutePins::slot_epoch` rejects a schedule below the library minimum
or with an overflowing next power of two. It uses
`EpochSchedule::custom(slots_per_epoch, slots_per_epoch, epoch_warmup)`.
The anchor must have no predecessor and `epoch(anchor_slot) = anchor.epoch`.
The route revision, Solana epoch and Post Fiat activation height are separate
coordinates (`crates/types/src/solana_bridge.rs:117-164`, `crates/node/src/execution_actions.rs:3219-3273`).

| Boundary | Check |
| --- | --- |
| Deposit guest | Computes `B`, verifies the signature at `C`, emits set hash, stake and slots. It takes no claimed epoch or schedule (`programs/pfusdc-sol-mainnet-ingress/src/lib.rs:508-542`). |
| Deposit execution | Compute `e = epoch(C.slot)`. Require `client_at(e)` and exact set hash and total. Require `B.slot ≥ anchor_slot` and `epoch(B.slot) ≥ e.saturating_sub(1)`. Slot ordering limits the deposit to the same or immediately previous epoch (`crates/execution/src/solana_bridge.rs:143-170`, `crates/execution/src/solana_bridge.rs:198-208`). |
| Recorder guests | Independently construct the schedule and require `get_epoch(block.slot)` to equal the trusted epoch for keys or trusted epoch plus one for handoff (`programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:98-131`, `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:169-179`, `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:233-239`). |
| Handoff execution | Recheck recorder, version, schedule, warmup, slot floor and epoch mapping (`crates/types/src/solana_bridge.rs:467-480`). |

**Cross-epoch example.** In the 100-slot test, deposit 1011 uses the
certificate at 1101 and needs the epoch 11 client. The receipt keeps 1011.
A tip at 1201 is too late (`crates/execution/src/solana_bridge.rs:1600-1630`).
The observer writes ranks for its own slot and the exporter loads the
target's `set.bin` even for a descendant. If the set changes across that
boundary, ledger support alone cannot ensure a usable witness.
See `ops/sol-public-node/agave-4.4.1-observer.patch:352-375` and `tools/pfusdc-sol-capture/src/public.rs:155-174`.

### 7.2 Governed anchors and recorder handoffs (Alpenglow DIV-4, SoK DIV-1)

**Replay boundary.** The executing Post Fiat height controls admission.
The safety profile is mandatory from 4096 on WAN devnet-2 and Testnet-1,
from 32 on local fixtures, and immediately on other chains. These are
proposed consensus cutovers. Deployment remains unverified. Until then,
legacy profiles retain their old semantics. Safety profiles enforce all
checks immediately and cannot downgrade. At cutover, legacy routes stop
accepting proofs until governance installs a verified revision. Backdating
the activation field cannot bypass this rule.

**Option A.** Governance installs a slot floor, ranked set commitment,
decimal total stake and known-key commitment. Revisions preserve family,
source domain and binding. Except for deposit-key rotation, the anchor slot
must advance and its epoch cannot precede the current client. Higher
revisions supersede lower ones for the same route.
See `crates/types/src/solana_bridge.rs:14-74`, `crates/node/src/execution_actions.rs:3240-3273`
and `crates/types/src/market_nav_asset_types.rs:3989-3996`.

The re-anchor tool handles rollover without a proved handoff. It checks for unfinished prior deposits, can use the new
epoch's first slot as floor, compares observer PoH and parent against
finalized RPC, reads back the governed revision and records missed rows.
With warmup off, the relay stops at the next epoch boundary pending re-anchor.
The slot floor does not authenticate a particular bank hash.
See `ops/sol-live/mainnet-relay.py:97-104`, `ops/sol-live/mainnet-relay.py:157-162`, `ops/sol-live/reanchor-mainnet.py:151-177`, `ops/sol-live/reanchor-mainnet.py:201-254`
and `ops/sol-live/mainnet-go.py:186-215`.

**Required operator procedure under Option A.** Use the two-epoch lookahead
in Alpenglow section 1.5. At the end of `e−1` the paper fixes the set for `e+1`.
At the start of `e`, independently reconstruct and compare it across
separately operated clients and data providers. Check genesis, schedule,
vote-key registration, rank order, total stake and commitments. Stage the
review in advance and alert before rollover. Withhold approval on mismatch.
Reconcile outstanding deposits before moving the floor. Confirm the installed
profile and client before reopening. The scripts above do not enforce
independent multi-client agreement or automatic advance ratification.

At an illustrative 400 ms per slot, 432,000 slots take 48 hours and
Alpenglow Table 10's 18,000 slots take two hours. A recurring oracle would
face 12 changes per day in the latter case. The profile takes the source
schedule (`ops/sol-live/profile.py:165-170`). The 432,000-slot test fixture
is at `ops/sol-live/test_reanchor_mainnet.py:21`. Neither number is a
universal guest constant.

**Option B recorder path.** The recorder batches 1–32 vote
accounts. Tag 0 writes current keys (`PFSOLKY1`). Tag 1 records runtime
total and per-vote weights for the next epoch (`PFSOLNX1`). Tag 2 publishes
those rows as `PFSOLST1` only in the labeled epoch. Stake rows contain vote
address, node key, u64 stake and BLS key. The guest requires a changed,
funded, non-executable recorder-owned account in the verified delta.
See `solana/pfusdc-recorder/src/lib.rs:15-22`, `solana/pfusdc-recorder/src/lib.rs:43-100`,
`solana/pfusdc-recorder/src/lib.rs:127-153` and `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:136-165`.

The parser rejects repeated vote accounts and excess weight. It filters
zero stake and invalid keys, excludes duplicate eligible node or BLS keys,
then orders by descending stake and ascending key. Missing weight stays
in the denominator. The known table must be strictly byte-sorted. Its hash
covers `postfiat.pfusdc.solana.known_keys.v1`, u32 count and keys.
See `programs/pfusdc-sol-mainnet-ingress/src/recorder.rs:82-125` and `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:188-201`.

| Journal | Statement and transition |
| --- | --- |
| Common 99-byte prefix | Tag 8, recorder 32, slot u64, shred version u16, slots per epoch u64, warmup u8, epoch u64, trusted set hash 32 (`programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:27-51`). |
| `PFSOLKP2` | Adds count u32 and deduplicated keys under trusted-set finality. This journal cannot by itself update the ledger table (`programs/pfusdc-sol-mainnet-ingress/src/recorder.rs:59-77`, `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:59-67`, `crates/types/src/solana_bridge.rs:349-364`). |
| `PFSOLHP3` | Adds new set hash 32, total u64, listed stake u64 and known-table hash 32, totaling 179 bytes (`programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:70-88`). |
| Legacy `PFSOLHP1` | 171 bytes without listed stake. Requires no prior ranked handoff and a pin different from `SOLANA_RELEASE_HANDOFF_VKEY` (`crates/types/src/solana_bridge.rs:453-466`). |

Both new witnesses insert one PoP per trusted rank immediately after the
trusted set, then a u32 count and that many 96-byte proofs. KP2 checks the
sorted unique recorded keys. HP3 checks every new rank in order before
accepting finality. Safety profiles reject both HP1 and the old 179-byte
HP2. Archived proofs remain usable only on the legacy path.
Every signer must be known. The new set verifies its own certificate.
The fast signers, or the intersection of notarizers and finalizers on
the slow path, must also carry at least `old_total − floor(old_total/3)`
under the old weights. This extra overlap check applies to handoffs.
A normal successor advances one epoch with matching predecessor commitments.
A same-epoch replacement must increase listed stake with unchanged total
and predecessor commitments.
See `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:203-216`, `programs/pfusdc-sol-mainnet-ingress/src/handoff.rs:233-282`
and `crates/types/src/solana_bridge.rs:481-512`.

The release-key constant points to the sibling package. Compare
`crates/types/src/solana_bridge.rs:516-518` and `programs/pfusdc-sol-ingress/program-info.json:38-39`
with `programs/pfusdc-sol-mainnet-ingress/program-info.json:37-44`.
The keys differ. Use the governed pin for verification.

### 7.3 Bounded `epoch_history` (#664)

`MAX_EPOCH_LAG = 16`. Genesis takes precedence over governance. A positive
activation height applies inclusively. `Genesis::for_new_chain` sets height 1.
Historical replay can leave `solana_epoch_history_bounds_v1_activation_height` unset.
See `crates/types/src/shielded_bridge_governance.rs:139-140`, `crates/types/src/solana_bridge.rs:5-7`, `crates/types/src/core_chain.rs:561-568`,
`crates/types/src/core_chain.rs:682-713` and `crates/execution/src/nft_escrow_asset_execution.rs:1707-1716`.

- A deposit-key-only revision carries the client and history forward and
  inserts the anchor. Other revisions start from their anchor. A forward
  handoff saves the outgoing client only if history is already nonempty
  (`crates/types/src/solana_bridge.rs:373-385`, `crates/node/src/execution_actions.rs:3340-3363`,
  `crates/types/src/solana_bridge.rs:436-445`).
- With bounds active, reject certificate and historical handoff epochs
  strictly below `client.epoch.saturating_sub(16)`. At epoch 30, epoch 14
  passes the age check and 13 fails. Historical changes need an authenticated
  entry or predecessor and must agree with a recorded successor's predecessor
  commitments. They leave the live client unchanged
  (`crates/execution/src/solana_bridge.rs:147-162`, `crates/types/src/solana_bridge.rs:418-435`).
- Prune on bounded handoff and route installation. Preserve the anchor for
  validation even when too old to sign an admissible deposit. Activation
  alone does not sweep the map (`crates/types/src/solana_bridge.rs:387-400`,
  `crates/types/src/solana_bridge.rs:432-445`, `crates/node/src/execution_actions.rs:3358-3363`,
  `crates/types/src/market_nav_asset_types.rs:4531-4550`).

**Expiry gap.** Lag measures distance from the ledger client. A stopped
client never ages by this rule. Neither this bound nor profile expiry in
Post Fiat blocks establishes a window shorter than Solana stake cooldown.
Historical key compromise remains a risk. Missing history can block even
an in-window deposit. There is no stale-proof override in this admission path.

## 8. Collateral, caps and privacy (SoK DIV-2 and DIV-3)

| Boundary | Enforced limit and residual exposure |
| --- | --- |
| Solana custody | The deployment helper sets 25,000,000 atoms per deposit and 500,000,000 cumulatively (25 and 500 USDC). A historical config at slot 472845687 encodes those limits. Current headroom requires a fresh read (`solana/deploy/bridge.py:34`, `solana/deploy/bridge.py:201-216`, `ops/sol-live/fixtures/mainnet-vault.json:2-16`). |
| Counter | Checked addition enforces both limits. Release leaves the cumulative counter unchanged, so withdrawals do not replenish capacity (`solana/pfusdc-vault/src/lib.rs:183-189`, `solana/pfusdc-vault/src/lib.rs:227`, `solana/pfusdc-egress-verifier/src/vault.rs:29-78`). |
| Source isolation | `spl:<genesis>:<vault>:<mint>` and `erc20_bridge_vault:…` use distinct domains. Family, domain and profile hash select a bucket. Chain, family and bucket select the Solana series (`crates/types/src/account_owned_asset_types.rs:369-393`, `crates/types/src/solana_bridge.rs:9-12`, `crates/execution/src/solana_bridge.rs:227-239`). |
| Reserve allocation | Count the receipt 1:1, allocate its value to supply, require an active bucket and increase counted and outstanding atoms (`crates/execution/src/nav_vault_asset_execution.rs:3339-3388`, `crates/execution/src/nav_vault_asset_execution.rs:3443-3496`). |
| Family exposure | Supply includes Orchard balances and respects optional family `max_supply`. Growth above the NAV circulating cap cannot exceed this receipt. A checkpoint raises the cap to the new supply (`crates/execution/src/nav_vault_asset_execution.rs:3236-3280`, `crates/execution/src/solana_bridge.rs:241-267`, `crates/execution/src/nav_vault_asset_execution.rs:3178-3196`). |

Ring-fencing preserves the origin of each claim and keeps Solana redemptions
against Solana custody. No Ethereum liquidity backstop follows from a shared
family name. Bucket tests reject Ethereum collateral and a different Solana vault
(`crates/types/src/tests.rs:4046-4079`). The family can still transmit economic risk. A synthetic credit
test funds a NAVCoin subscription from a Solana series
(`crates/execution/src/solana_bridge.rs:2105-2115`, `crates/execution/src/solana_bridge.rs:2472-2490`,
`crates/execution/src/solana_bridge.rs:2552-2570`). A false proof could bypass the economic
protection of the source vault limits.

**Destination limits.** Governance signs `0 < rolling_atoms ≤ cumulative_atoms
≤ 500,000,000` and positive `window_blocks` in `solana.safety`. At Post Fiat
height H, `check_mint_limits` adds the whole proposed batch to all gross
Solana credits for this source domain and separately to credits at heights
`H − window_blocks < h ≤ H`. Holds count. Burns, bucket changes and route
revisions never reset usage. Overflow, a future receipt or either excess
rejects the batch before any balance changes.

**Privacy.** Anyone can join depositor, recipient, amount, nonce and receipt
address across the public vault account and journal. The deposit ID, slot
and block ID make timing and flow analysis straightforward. A private proof
witness does not conceal the public transfer graph
(`solana/pfusdc-vault/src/lib.rs:239-244`, `programs/pfusdc-sol-mainnet-ingress/src/lib.rs:198-215`,
`crates/types/src/solana_bridge.rs:285-295`).

## 9. Data availability and standstill (SoK DIV-4)

A non-voting observer collects the shred and account data needed for
proving without assuming a Rotor relay or Votor voting role. The checked-in
implementation uses an Agave 4.4.1 capture patch for shreds, bank openings,
changed accounts and ranks. A generic Geyser feed alone supplies no guarantee
of that coverage (`ops/sol-public-node/run-node.sh:13-32`,
`ops/sol-public-node/agave-4.4.1-observer.patch:296-375`).

- The exporter searches 64 later slots, prefers a direct certificate and
  waits for eight distinct carrier slots before trying up to six descendant
  candidates (`ops/sol-live/observer-receipt.py:15-64`).
- While awaiting data, export polls every two seconds and declares a miss
  when the finalized observer head exceeds deposit slot plus 400. The relay
  records missed deposits and can continue. RPC failures can trigger a
  15-second retry (`ops/sol-live/mainnet-capture.py:98-122`,
  `ops/sol-live/mainnet-relay.py:148-162`, `ops/sol-live/mainnet-relay.py:197-218`).
- Alpenglow sections 3.3–3.4 and Table 10 describe a roughly ten-second
  standstill trigger and 5% timeout growth per leader window. Those are
  consensus parameters. Bridge polling cannot guarantee Repair or delivery.
  Preserve the original receipt and archive through delays. Never infer
  nonpayment from a timeout or ask a depositor to repeat a transfer.

### Expired ingress and refund verification

A depositor can use a PFSOLRC2 nonce of `PFEXP001 || expiry_height:u64 ||
salt:16`. The deposit ID binds these bytes. Credit stops at the exclusive
Post Fiat deadline. Legacy random nonces have no implicit timeout.

With a safety profile and the voted bridge exit root active, anyone can
submit `solana-expired-deposit-exclusion-v1` through `solana_bridge_proof_v1`.
Use the 144 receipt bytes as `proof` and the 32-byte receipt address as
`public_values`. Even after route retirement, `exclude_expired` checks the
binding, recomputes the deposit ID and requires a nonzero, reached deadline
and no credit or exclusion on any revision. The permanent exclusion
prevents all subsequent credits. A preimage alone proves no custody.

The node appends exclusions sorted by deposit ID after withdrawals and Arc
cancellations in the voted root. Each SHA3-384 leaf binds route, deposit ID,
deadline and exclusion height under `postfiat.solana.deposit_exclusion.v1`.
`solana_refund_witness` reconstructs the path. In `crates/pfusdc_proofs`,
`verify_solana_refund_v1` checks checkpoint finality against independent
genesis, parent checkpoint and committee pins, then the exact receipt leaf
and path at that height. A source payout still needs a vault-owned receipt
check, one-time consumption and transfer to its recorded depositor. This
verification path does not itself move SPL tokens.

## 10. Exit, cancellation and settlement

The [refund design](solana-exit-refund-design-20261124.md) covers a pending
burn. The release tables bind WAN devnet-2 and its genesis to heights 1841
and 1890. The first covers revision 8. The second covers matching family
buckets in the same pinned Solana custody (`crates/types/src/solana_exit.rs:17-32`,
`crates/types/src/solana_exit.rs:49-53`, `crates/types/src/solana_exit.rs:96-138`).

| Transition | Checks and effect |
| --- | --- |
| Burn | Require governance opening, reconciled full backing and canonical series. The second release checks the destination key and governed minimum (default 300,000 atoms). Debit the line and move outstanding value to the redemption queue (`crates/execution/src/nav_vault_asset_execution.rs:8294-8358`, `crates/execution/src/nav_vault_asset_execution.rs:8430-8446`, `crates/execution/src/nav_vault_asset_execution.rs:8475-8526`, `crates/types/src/solana_exit.rs:186-191`). |
| Prove | Payout tag 2 and cancel tag 10 both refuse while paused. Check chain, known prior checkpoint and committee, result and Groth16 proof. Checkpoint-only updates require the latest prior. The Post Fiat egress committee builder requires active ML-DSA-65 entries (`crates/pfusdc_proofs/src/lib.rs:518-544`, `solana/pfusdc-egress-verifier/src/values.rs:81-106`, `solana/pfusdc-egress-verifier/src/lib.rs:323-381`, `solana/pfusdc-egress-verifier/src/lib.rs:501-522`, `solana/pfusdc-egress-verifier/src/groth16.rs:17-50`). |
| Pay or cancel | Both check route and aliases and create the same PDA seeded by `egress-burn` and SHA-256 of the burn. Paid byte 1 accompanies vault release. Cancelled byte 2 requires the destination owner or pause authority to sign and moves no tokens. Existing markers prevent replay (`solana/pfusdc-egress-verifier/src/lib.rs:18-26`, `solana/pfusdc-egress-verifier/src/lib.rs:175-185`, `solana/pfusdc-egress-verifier/src/lib.rs:384-495`). |
| Review | Signer tooling checks the pending burn, finalized marker owner and byte, single top-level verifier instruction, burn fields and, for payment, token deltas. An inner verifier call fails review (`ops/sol-live/exit_review.py:66`, `ops/sol-live/exit_review.py:284-343`). |
| Settle | `solana_exit_r8_paid:<packet>:<slot>:<index>:<signature>` retires queue, counted reserves and allocations. `solana_exit_refund:<packet>:<slot>:<signature>` restores the burner's same-series line and bucket outstanding, reduces queue and leaves reserves unchanged (`crates/types/src/solana_exit.rs:292-357`, `crates/execution/src/nav_vault_asset_execution.rs:8693-8746`, `crates/execution/src/nav_vault_asset_execution.rs:8770-8830`, `crates/execution/src/nav_vault_asset_execution.rs:8850-8914`). |

Settlement is **validator-attested**. The first release requires unanimity.
Under the second, paid and refund decisions require at least
`floor(2n/3)+1` signatures, five of six. The node consumes the signed
decision. It does not verify a Solana marker proof. Honest review is
essential to cross-chain exclusion. Either terminal state prevents a second
settlement. An absent trustline blocks refund. A burn can remain pending.
See `crates/types/src/solana_exit.rs:193-224`, `crates/types/src/external_lane_types.rs:205-209`,
`crates/node/src/solana_exit_governance.rs:100-149` and `crates/node/src/solana_exit_governance.rs:255-289`.

## 11. Formal verification boundary and regression evidence

| Lean 4 result | Scope |
| --- | --- |
| #626 / #571 | `pfsolrc2_recipient_roundtrip` proves canonical encoding, injectivity and separation from legacy addresses. Layout lengths differ and genesis rejects mismatched journal formats (`formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:810-817`, `formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:903-910`, `formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:946-974`, `formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:999-1006`). |
| #586 | Authenticated genesis binds the compact-vote activation height. Rejection of a forged height assumes collision resistance (`formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:109-119`, `formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:196-204`, `crates/pfusdc_proofs/src/lib.rs:253-266`). |
| #608 | Extra transition fields are rejected. The single registry update theorem uses `activatedBelowProposal`. This concerns Post Fiat committee changes, separate from Solana handoffs (`formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:575-584`, `formal/lean/bridge-finality/BridgeFinality/OptionDSolanaAndGenesis.lean:612-635`, `crates/pfusdc_proofs/src/lib.rs:600-664`). |
| Accounting and history | `OptionDSolanaAndGenesis.bridge_hold_conservation` covers holds. `SolanaBridge.solana_batch_cap_bound` bounds NAV cap growth. `solana_epoch_authenticated_validator_binding`, `stale_certificate_rejected`, `lag_boundary_preserves_credit` and `bounded_handoff_invariant` cover authenticated history and the 16-epoch boundary. |
| Governed anchor (§5) | `GovernedIngress.anchor_authenticated` requires the per-key verifier and both commitment openings, with distinct keys and canonical ranks. For explicit proofs the verifier models PoP verification. `registered_anchor_authenticated` requires Mainnet genesis, no explicit proofs, valid keys and exact stake coverage. It assumes governance authenticated registration. |
| Gross credits (§§6, 8) | `GovernedIngress.credit_spec`, `no_duplicate_credit` and `no_overmint` cover the whole batch and historical gross credits in one source domain. The rolling window includes credits aged strictly fewer than `window_blocks`. |
| Exclusion (§9) | `GovernedIngress.credit_before_expiry` requires credit strictly before the deadline. `safe_reachable` and `refund_excludes_credit` keep excluded IDs disjoint from credits and require the exact expired leaf and checkpoint height for refund verification. |

The [governed model](../../formal/lean/bridge-finality/BridgeFinality/GovernedIngress.lean)
assumes authenticated route inputs, commitment openings, BLS pairing results,
checkpoint finality and Merkle verification. The epoch model assumes
`HandoffProofSound` and simplifies the schedule. Arithmetic uses natural
numbers with an explicit gross issuance overflow guard.

The [Rust trace](../../crates/execution/tests/lean_bridge_finality_conformance.rs)
uses real BLS vectors for explicit proofs and Mainnet key checks, synthetic post-SP1 journals, two profile revisions
and settlement paths. `Conformance.accepted_trace_exact` checks equality of
the modeled rows. It establishes no general Rust equivalence, capture
availability, SPL payout or end-to-end solvency.

Regression evidence includes six-replica legacy proof fixtures, ranked
handoffs, root-format admission, lag 16 versus 17 and both settlement orders
(`crates/node/src/tests/solana_bridge_tests.rs:110-205`,
`crates/execution/src/solana_bridge.rs:1692-1749`, `crates/execution/src/solana_bridge.rs:2023-2102`,
`crates/execution/src/solana_bridge.rs:2620-2777`, `crates/execution/src/solana_bridge.rs:1192-1301`).
The pause-key rehearsal uses a local test key (`solana/pfusdc-egress-verifier/tests/pause_cancel_rehearsal_LOCAL_TEST_KEY.py:168-176`).

## 12. Out of Scope for Testnet-1 / Tracked Engineering Follow-Ups

Keep exposure capped while governance supplies the trust root. Proof-based
rotation can reduce recurring votes only after the handoff checks hold under churn.

| Testnet-1 reality at this evidence boundary | Pre-mainnet gate |
| --- | --- |
| Governed anchors remain a TTP. Recorder handoffs require known signers and old stake overlap (section 7). | Before lifting small caps, demonstrate independent set agreement and continuous authenticated rotation under churn. Qualify Option B end to end. Option C direct derivation from finalized vote and stake state is absent from this path. |
| Execution binds certificate epochs. Lag 16 depends on activation and client progress (section 7). | Confirm activation and enforce freshness strictly inside verified unbonding limits even during a stall. Rehearse recovery for expired deposits without admitting stale certificates. |
| Descendant proofs exist. Capture may use an earlier set. The parser lacks switch handling (sections 4–7). | Replay cross-epoch descendants and optimistic parent switches against the exact deployed Agave release. Verify ignored-slice semantics, padding and last flags with positive and negative vectors. |
| Both finality paths admit the same amounts. Source and family limits differ (sections 5–8). | Before institutional exposure, activate the safety limits and add a governed fast-only threshold allowing a fast-certified descendant. Verify isolation under NAVCoin losses. |
| Eager execution and stable formats are assumed (section 4). | On equivocation, conflicting finality, restart, unexpected fork or execution change, halt intake and credit, preserve evidence and reconcile custody against liabilities before governed resumption. Prove the halt works beyond the relay. |
| The observer can miss a deposit. Exit cancellation cannot recover it (sections 9–10). | Demonstrate independent archival capture and restoration through standstill. Retain shreds, preimages, deltas, sets and paths until reconciliation. Require a tested recovery rule excluding later double credit. |
| WAN payments are recorded. Testnet-1 exit completion remains unverified (sections 1, 10). | Verify the network-specific descriptor, keys, deployed program bytes and authorities. Demonstrate paid, cancelled, refunded and replay-rejected outcomes on that network before public admission. |

## 13. Admission decisions at `db159c4e1`

Follow a receipt through two different clocks. Its slot identifies the
deposit. The certified tip can be later and determines the signing epoch.
`crates/execution/src/solana_bridge.rs` · `apply_proof` checks profile
activation, expiry, supersession, verification key and size bounds.
`credit_verified` decodes `SolanaDepositPublicValues` and checks account
format. It uses `SolanaRoutePins::slot_epoch` on `certificate_slot`,
then `SolanaRouteState::client_at` to authenticate set hash and total stake.

With `solana_epoch_history_bounds_v1` active and client epoch 100, epoch 83
is too old. Epoch 84 passes only the lag comparison under `MAX_EPOCH_LAG = 16`
(`crates/types/src/solana_bridge.rs`). It still needs retained history, an
active route and valid evidence. If the client stalls at 100, this comparison
does not get stricter as real time passes.

The following are separate review decisions before raising exposure.

- **Source semantics.** Check the actual voter rule for eager execution,
  signer-key uniqueness and proof of possession against the pinned source
  release. `ValidatorSet::new` checks list and weight bounds. Its hash commits
  to the supplied ranks without independently certifying their provenance.
  Replay a first-slot parent change against the source client and compare
  the final bank and receipt set. Halt on an unsupported format or divergence.
- **Exposure.** Model the weaker accepted path. Two 60% quorums can intersect
  in exactly 20% of stake. A strict honest overlap for that pair needs less
  than 20% adversarial stake. A separate 80% fast certificate does not raise
  the slow-path bound. The safety profile bounds cumulative and rolling
  credits across route revisions independently of source counters.
- **Recovery.** Preserve the original deposit, descendant links and signing
  set before advancing history. Require an independent freshness observation
  before resuming after a standstill. Never treat the exit refund as evidence
  of an ingress cancellation. Verify the finalized exclusion in section 9
  and require one-time source consumption before releasing custody.

Tests in `crates/execution/src/solana_bridge.rs` cover the existing decisions
in `solana_bridge_descendant_epoch_selects_the_client_and_preserves_receipt_slot`,
`solana_epoch_history_bounds_v1_rejects_stale_deposits_and_preserves_pre_activation_replay`,
`solana_bridge_verified_receipt_credits_the_source_series_and_rejects_replay`
and `a_paid_burn_cannot_be_refunded`.

## Appendix: Academic Literature & Standards

The catalog lists Kobi Sliwinski in entry 1. The July 22, 2025 v1.1 title page credits Quentin Kniep, **Jakub Sliwinski** and Roger Wattenhofer. Use that versioned PDF for thresholds. Entry 2 pins the proof-of-possession draft used above.

1. [Solana Alpenglow Consensus Whitepaper (v1.1)](https://github.com/rogerANZA/Alpenglow-White-Paper/blob/main/Alpenglow-v1.1.pdf) — Quentin Kniep, Kobi Sliwinski, Roger Wattenhofer (2025).
2. [BLS Signatures](https://www.ietf.org/archive/id/draft-irtf-cfrg-bls-signature-06.html) — D. Boneh, J. Bradley, S. Gorbunov, R. Wahby, H. Wee, C. Wood, Z. Zhang (2025).
3. [SoK: Communication Across Distributed Ledgers](https://eprint.iacr.org/2019/1128) — Alexei Zamyatin, Mustafa Al-Bassam, Dionysis Zindros, Eleftherios Kokoris-Kogias, Pedro Moreno-Sanchez, Aggelos Kiayias, William J. Knottenbelt (2021).

| Paper invariant | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| [1] Finality depends on the voting path, executed block and correct ancestry | Check stake-weighted fast or slow certificates and authenticate descendant links | `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs` · `verify_finality`, `verify_aggregate` | Source execution and parent-switch equivalence remain assumptions |
| [2] Fast aggregate verification requires a valid proof of possession for every public key (§3.3). | Explicit witnesses verify each PoP under a separate domain. Mainnet keys-only anchors rely on Vote program registration and governance authentication (§5.2). | `programs/pfusdc-sol-mainnet-ingress/src/certificate.rs` · `verify_possessions`, `verify_aggregate` | Possession alone establishes neither stake nor epoch membership. The caller must authenticate the validator set. |
| [3] An authenticated cross-ledger message still needs a trust root, availability and replay control | Bind the epoch client, route and unique receipt to a source series | `apply_proof`, `credit_verified`, `SolanaRouteState::client_at` | Governed bootstrap, stalled-client exposure and source payout integration |
