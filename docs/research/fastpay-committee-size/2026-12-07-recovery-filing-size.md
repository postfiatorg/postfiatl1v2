# What a FastPay recovery filing holds, and a format that fits 25 validators, 7 and 8 December 2026

**Question.** On the root-key validator profile the validator set is capped at 7
because a FastPay recovery filing must fit in 131,072 B. What is in that filing, how
does it grow with the number of validators, and which encoding lets 16 or more fit?

**Answer (7 December).** The cancel filing at 5 of 7 signers is 117,682 B because every ML-DSA-87
signature and key is written as hex text and every cancel attestation repeats the
domain, the lock ID and the whole input list; it passes 131,072 B at 8 validators with
the longest allowed strings. Carrying the same signed bytes in binary with one shared
attestation header fits 31 validators (16 with a margin of 1.5), and also taking the
owner key and domain from the ledger and naming recipients by a 48 B digest fits 38
(25 with that margin, at 16 inputs).

**8 December.** The built compact form ([#604](https://github.com/postfiatorg/postfiatl1v2/pull/604), draft, not merged) fits 28
validators at 64 inputs with the longest strings, and 25 with 10 % spare: measured at 25,
computed above. The RPC v2 apply-full frame has 8.4 % spare at 25 (measured). See the
last section.

## What was worked out

- Commit `044fc9791` on `main` (contains #568 as `1d01597dc`).
- Measured: the existing test
  `root_fastpay_maximum_all_seven_responses_and_first_illegal_order`
  (`crates/node/tests/fastpay_profile_limits.rs`) builds both filings with
  `build_fastpay_recovery_filing`, real ML-DSA-87 keys and seven responses trimmed to
  five. It printed `signed_order=59636 certificate=106098 decision=117660
  reveal_filing=106120 cancel_filing=117682`. A scratch test with the same builder
  printed ML-DSA-87 sizes of 2,592 B (public key) and 4,627 B (signature), reproduced
  the longest-string filings of 108,195 B and 120,312 B, and showed that the encoder
  refuses a 64-input cancel at 5 of 7 (`LengthExceeded`).
- Read: the filing is `FastLanePrimaryTransactionV1` (tag 6 reveal with the full
  certificate, tag 7 cancel with `FastPayRecoveryDecisionRequestV1`,
  `crates/types/src/fastpay_recovery_types.rs:1217`). The 131,072 B limit is the
  canonical encoder itself (`FASTSWAP_MAX_INTENT_BYTES`,
  `crates/types/src/fastswap_types.rs:14`, checked at `:2071`). Execution requires each
  attestation's lock ID and inputs to equal the order's, and its domain and epoch to
  equal those of the relevant committee
  (`crates/execution/src/owned_transfer_recovery.rs:1670-1680`). Corrected on 8 December
  2026: the domain and epoch may differ from the order's after a committee rotation, so
  they are not always copies of what the receiver already has (see below). The quorum is `n − ⌊(n−1)/3⌋`
  (`fastpay_recovery_types.rs:253-255`).
- Computed: the size formulas below and the three formats A, B and C. Formats A, B
  and C are not built; their sizes are arithmetic from the field sizes of the
  measured filing.

The 117,682 B cancel at 5 of 7 with 16 inputs, 8 outputs and 4 memos of 512 B:

| Part | Bytes |
| --- | ---: |
| Outer frame, decision tag, schema, height, length | 22 + 46 + 53 + 8 + 8 = 137 |
| Signed order: 8 recipient keys in hex (41,696 with their fields), owner key in hex (5,192), owner signature in hex (9,262), 16 inputs (1,800), memos (1,128), domain and the rest | 59,636 |
| Attestation list tag and count | 66 + 8 = 74 |
| 5 attestations, each 9,262 B of hex signature plus a 2,297 B copy of domain, lock ID and inputs, plus 8 | 5 × 11,567 = 57,835 |
| Total | 117,682 |

Formula with q signers, k inputs and validator IDs of 11 B (each longer ID adds its
extra bytes once per signer):

- today: cancel = 58,055 + 112k(q + 1) + 9,764q + 11q (the same as `fast-lanes-v1.md`
  Section 6.3);
- A, one shared attestation header, hex kept: 58,055 + 112k + 9,270q + 11q;
- the compact encoding named in `fast-lanes-v1.md` Section 6.3 (binary votes, shared
  header, order still in hex): 58,055 + 112k + 4,643q + 11q;
- B, every signature, key and ID in binary, votes naming a committee index, lock ID
  recomputed: 29,319 + 56k + 4,628q;
- C, B plus owner key and domain read from the ledger and recipients named by a 48 B
  digest (a new order version): 6,257 + 56k + 4,628q.

## Numbers

Cancel filing (the larger of the two), in bytes. The limit is 131,072 B; 1.5 is the
margin of `validator-set-size-v1.md` S3, since `fast-lanes-v1.md` Section 6.3 has no
margin rule of its own.

| Format | Inputs | 7 (q 5) | 16 (q 11) | 22 (q 15) | 25 (q 17) | Largest n | Largest n at 131,072 / 1.5 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Today, hex text | 16 | 117,682 | 187,084 | 233,352 | 256,486 | 8 (7 with longest strings) | 2 |
| Today, hex text | 64 | 149,938 | 251,596 | 319,368 | 353,254 | 4 | 1 |
| A, shared header | 16 | 106,252 | 161,938 | 199,062 | 217,624 | 10 | 2 |
| A, shared header | 64 | 111,628 | 167,314 | 204,438 | 223,000 | 10 | 2 |
| Named compact encoding | 16 | 83,117 | 111,041 | 129,657 | 138,965 | 22 | 7 |
| Named compact encoding | 64 | 88,493 | 116,417 | 135,033 | 144,341 | 20 | 5 |
| B, all binary | 16 | 53,355 | 81,123 | 99,635 | 108,891 | 31 | 17 |
| B, all binary | 64 | 56,043 | 83,811 | 102,323 | 111,579 | 31 | 16 |
| C, binary and ledger references | 16 | 30,293 | 58,061 | 76,573 | 85,829 | 38 | 25 |
| C, binary and ledger references | 64 | 32,981 | 60,749 | 79,261 | 88,517 | 38 | 23 |

The named compact encoding gives 116,417 B at 11 of 16 with 64 inputs, which agrees
with the spec's estimate of 116 to 117 KB. It reaches 22 only at 16 inputs and does
not reach 25.

What each format changes:

- A: the cancel request encoding and `verify_fastpay_cancel_attestations_v1`; the
  receiver rebuilds each attestation from the order and the committee. Signers and
  stored state do not change, and nothing that a validator checked before is lost.
- B: a new filing codec beside tags 6 and 7, and the builders in the node, the WASM
  wallet and the web wallet. Signers keep signing the same hex-text messages; the
  receiver turns the binary fields back into hex before verifying. The receiver needs
  the committee of the named epoch to map indices to validators, which it already
  needs to check the signatures. Nothing new is stored, and the committed certificate
  form can stay as it is.
- C: everything in B, plus a new order version (outputs name a digest instead of a
  full key), which changes what owners sign, the lock preimage, the signer guard and
  the wallets. Validators must keep the owner's key rows for the whole recovery
  window; a node restored without that row cannot check the filing.

## How to repeat

```
cargo test -p postfiat-node --features new-devnet-accounts --test fastpay_profile_limits \
  root_fastpay_maximum_all_seven_responses_and_first_illegal_order -- --nocapture --exact
```

The table:

```
python3 -c '
q=lambda n:n-(n-1)//3
F={"today":lambda n,k:58055+112*k*(q(n)+1)+9775*q(n),"A":lambda n,k:58055+112*k+9281*q(n),
"named":lambda n,k:58055+112*k+4654*q(n),"B":lambda n,k:29319+56*k+4628*q(n),"C":lambda n,k:6257+56*k+4628*q(n)}
for f,g in F.items():
  for k in(16,64):print(f,k,[g(n,k) for n in(7,16,22,25)],max(n for n in range(1,80) if g(n,k)<=131072),max([n for n in range(1,80) if g(n,k)<=131072/1.5] or [0]))'
```

The scratch test that printed each part is not in the repository; the formulas above
and this script give every number in the table.

## Not measured

- Formats A, B and C and the named compact encoding are not built; their sizes are
  computed.
- B assumes every packed field is lower-case hex when it is signed; no such check was
  found for output keys and input IDs, so B may need a rule at signing or a flag per
  field. Corrected on 8 December 2026: the owner key, the owner signature and the
  votes are not guaranteed lower-case either, and the built codec uses a flag per
  field (see below).
- The JSON body on the RPC (capped at 262,144 B) must also carry the binary form.
- Unwrap filings, block limits for several large filings in one block, and the FastPay
  RPC v2 frames were not sized. (On 8 December unwrap filings were measured and the
  RPC v2 frames computed; see below.)
- No run on separate machines; the sizes do not depend on the network.

## 8 December 2026: the compact filing built

The codec is commit `59bd8d710` on branch `fastpay-compact-recovery-filing`
(`crates/types/src/fastpay_compact_filing.rs`); [#604](https://github.com/postfiatorg/postfiatl1v2/pull/604) at `d9745d766` (draft, not merged) wires it as
tags 9 and 10, takes the transaction ID over the compact bytes, carries them as base64
in JSON and raises the root-key profile caps to 25 validators and 64 inputs. It
changes nothing that is signed. Decided for #604 and not built yet: the compact filing
and both caps are to switch on at a genesis activation height, as the compact vote format
does. A chain without it will keep today's rules exactly (7 validators, 16 inputs,
hex-text filings only), so an existing chain replays unchanged, and compact filings will
be refused outside the root-key profile. At `d9745d766` the caps apply with no
activation height.

**Reversibility.** Today's code does not guarantee lower-case hex for the owner key and
signature (`hex_to_bytes` accepts upper case, `crates/crypto_provider/src/lib.rs:268-288`),
the recipient keys (no check found on the V3 path), the input IDs (only equality with a
ledger object ID) or the votes. A vote that fails to decode or verify is skipped, not
refused (`crates/execution/src/owned_transfer_recovery.rs:396-402`), so an accepted reveal
may carry extra votes with any text. The codec therefore packs a field only when it is
lower-case hex of the expected length, writes other lower-case even-length hex with a
length, and carries anything else as text. Rebuilt values (the order lock ID; each
attestation's lock ID and inputs, from the order; its domain and epoch, from one shared
header) have an explicit fallback when they differ. The decoder refuses an explicit form
where the rebuilt one gives the same value, so each filing has one encoding. The codec
encodes every filing whose inner certificate or request bytes exist and whose compact
form is within 131,072 B, and gives back the identical struct; it
does not rely on execution accepting the filing.

**Tests** (all pass; `postfiat-types` 7 passed, 0 failed, with and without
`new-devnet-accounts`, at `59bd8d710`; 8 passed with `new-devnet-accounts` at `d9745d766`,
with the variants test added there):

| Test | Cases | Result |
| --- | --- | --- |
| `compact_filing_round_trips_real_builder_filings` (`postfiat-rpc-sdk`) | 72 filings from the real builder with ML-DSA-87 keys: n 1, 4, 7; 1, 16, 64 inputs; transfer and unwrap; fixture and longest strings | struct, tag 6/7 bytes and every signed string equal; every signature verifies after expansion; re-encoding equal |
| `compact_reveal_round_trips_generated_filings` | 4,000 | ok |
| `compact_cancel_round_trips_generated_filings` | 10,000 | ok |
| `compact_generated_filings_cover_every_text_shape` | 3,000 reveals and 3,000 cancels: 2,805 and 729 representable with the root feature (338 cancels without), 1,864 with non-hex text | ok |
| `compact_decoding_refuses_trailing_short_and_unknown_forms` | trailing byte, every prefix, unknown tag, kind or flag, over-cap length | ok |
| `compact_decoding_refuses_non_minimal_forms` | each non-minimal form | ok |
| `compact_decoding_refuses_explicit_attestation_forms` | explicit attestation or header equal to the rebuilt one | ok |
| `compact_mutations_decode_only_to_their_own_encoding` | 4,000 × 8 mutations | ok |
| `compact_variants_carry_base64_and_take_their_id_from_the_compact_bytes` (`d9745d766`) | base64 JSON form; the ID taken over the compact bytes differs from the tag 6/7 ID | ok |
| `root_fastpay_long_validator_ids_encode_with_a_valid_distinct_quorum` (`postfiat-node`, `d9745d766`) | 25 real ML-DSA-87 members, 255 B IDs, 128 B chain ID, 96 B assets, 64 inputs, through the real builder; encodes only | sizes at 25 measured, each asserted against its margin except the apply-full frame |
| `root_fastpay_maximum_responses_at_the_profile_bound_and_first_illegal_order` (`d9745d766`) | a real 25-validator chain, fixture strings, 64 inputs: reveal and cancel executed; 65 inputs refused | ok |
| `root_fastpay_admission_install_and_committee_ceiling` (`d9745d766`) | a 26th validator at genesis and admission, a 26-member committee | refused |

**Sizes**, reveal / cancel in bytes, with q = 21 at 30 and 31. Today's form is measured
at 7 validators or fewer where the encoder accepts it, the compact form at 1, 4 and 7
(printed by the round-trip test, not asserted) and at 25 with 64 inputs; every other number is
computed, from formulas that reproduce the measured values exactly. The planned form is
the compact encoding of `fast-lanes-v1.md` Section 6.3; the index form names each
voter by a 1 B committee index; the ledger form also takes the owner key and domain
from state. 117,964 B is 131,072 B with 10 % spare.

Longest strings, 16 inputs:

| Form | 7 | 16 (computed) | 22 (computed) | 25 (computed) | 30 / 31 (computed) | Largest n ≤ 131,072 / ≤ 117,964 (computed) |
| --- | --- | --- | --- | --- | --- | --- |
| Today | 108,195 / 120,312 | 165,345 / 191,844 | 203,445 / 239,532 | 222,495 / 263,376 | 260,595 / 311,064 | 7 / 5 |
| Planned (computed) | 85,060 / 85,192 | 114,448 / 114,580 | 134,040 / 134,172 | 143,836 / 143,968 | 163,428 / 163,560 | 20 / 16 |
| Compact | 55,054 / 55,069 | 84,358 / 84,379 | 103,894 / 103,919 | 113,662 / 113,689 | 133,198 / 133,229 | 29 / 25 |
| Compact + index (computed) | 53,779 / 53,794 | 81,553 / 81,574 | 100,069 / 100,094 | 109,327 / 109,354 | 127,843 / 127,874 | 31 / 26 |
| + ledger (computed) | 50,951 / 50,966 | 78,725 / 78,746 | 97,241 / 97,266 | 106,499 / 106,526 | 125,015 / 125,046 | 32 / 28 |

Longest strings, 64 inputs:

| Form | 7 | 16 (computed) | 22 (computed) | 25 (computed unless marked) | 30 / 31 (computed) | Largest n ≤ 131,072 / ≤ 117,964 (computed) |
| --- | --- | --- | --- | --- | --- | --- |
| Today | 113,571 / 152,568 (computed: the encoder refuses it) | 170,721 / 256,356 | 208,821 / 325,548 | 227,871 / 360,144 | 265,971 / 429,336 | 4 / 2 |
| Planned (computed) | 90,436 / 90,568 | 119,824 / 119,956 | 139,416 / 139,548 | 149,212 / 149,344 | 168,804 / 168,936 | 19 / 14 |
| Compact | 57,790 / 57,805 | 87,094 / 87,115 | 106,630 / 106,655 | 116,398 / 116,425 (measured) | 135,934 / 135,965 | 28 / 25 |
| Compact + index (computed) | 56,515 / 56,530 | 84,289 / 84,310 | 102,805 / 102,830 | 112,063 / 112,090 | 130,579 / 130,610 | 31 / 26 |
| + ledger (computed) | 53,687 / 53,702 | 81,461 / 81,482 | 99,977 / 100,002 | 109,235 / 109,262 | 127,751 / 127,782 | 31 / 26 |

Fixture strings (10 B IDs, 17 B chain ID, 3 B asset), largest n ≤ 131,072 / ≤ 117,964 (computed):

| Form | 16 inputs | 64 inputs |
| --- | --- | --- |
| Today | 8 / 7 | 4 / 4 |
| Planned | 22 / 17 | 20 / 16 |
| Compact | 31 / 28 | 31 / 26 |
| Compact + index | 31 / 28 | 31 / 26 |
| + ledger | 32 / 28 | 31 / 28 |

The 8 recipient keys take 20.7 KB of every transfer and are signed. Self-contained
validator IDs cost 255 B per vote with the longest IDs, 3 validators of capacity at 64
inputs (28 against 31 with an index) and nothing with short IDs.

**Found besides size** (read at `main` `81c0a4587`; time from the measured ML-DSA-87
check of 255.8 µs):

- Without the change of transaction ID that #604 makes, the tag 6/7 bytes hashed for
  it are capped at 131,072 B and would refuse a filing at admission from about 10 to 16
  validators (computed).
- The 64 fast payment effects per block have a count cap and no byte cap. Measured by a test
  for #604 that is not pushed yet
  (`root_fastpay_largest_block_of_anchored_effects_against_block_limits`):
  64 of the largest effects at 25 and 64 make a 16,463,796 B proposal file and a
  16,509,751 B block file, about twice the 8,388,608 B local JSON reader for those files;
  29 fit with 10 % spare. At 7 and 16 they are 7,538,036 B and 7,583,991 B (9.6 % spare).
  Outside the root-key profile the 4 MiB frame already refuses the proposal at 7 and 16
  (7,261,388 B). A larger reader limit on the root-key profile is decided for #604 and
  not built yet.
- The RPC v2 vote count is a literal 16 outside the root profile. RPC v2 refuses a
  requester ID over 128 B; the votes in its frames carry the committee's IDs of up to
  255 B. The apply-full frame measured 120,070 B at 25, 64 inputs and the longest
  strings: 11,002 B under its 131,072 B limit, 8.4 % spare instead of 10 %. That limit
  is a node setting for wallet-to-validator traffic and is not stored in blocks, so the
  cap stays 25; carrying the frame's input IDs as raw bytes (about 3 KB at 64 inputs)
  restores 10 %. The earlier computed 117,804 B assumed 128 B vote IDs.
- Not binding at 25: verification units (a reveal 36, a cancel 770 of 3,072 per batch),
  fees, time (a worst-case block about 0.7 s against deadlines of 15 s or more,
  computed), the signer guard (per input), the committee rules (only the quorum and a
  minimum of 4), consensus L4, L5 and L6.
- The committee equals the validator set; nothing checks that again when the set
  changes before the next committee epoch.
- A block after a view change (L12 of `validator-set-size-v1.md`) is estimated to fill
  its frame near 27 (computed).

**Three ways to 30** (computed; the compact cancel at 30 is 135,965 B with the longest
strings):

- Outputs that name a 48 B digest instead of the 2,592 B key: a new order version,
  115,613 B at 30 and 31, within the 10 % spare; it changes what owners sign, the lock
  preimage, the owned-object model and the wallets, about 3 to 4 engineer-weeks.
- A higher request limit, at least 151,073 B: fits 30 with spare, but the limit is
  shared with FastSwap intents and the transaction-ID encoder.
- A 1 B committee index: 130,610 B at 30, under 131,072 B without the spare, so only
  together with one of the two above.

## Links

- [#568](https://github.com/postfiatorg/postfiatl1v2/pull/568): the cap of 7 and the
  measured 106,120 B and 117,682 B.
- [FastPay and FastSwap on Post Fiat](https://github.com/postfiatorg/postfiatl1v2/blob/superstructure/manifests/docs/specs/fast-lanes-v1.md),
  Section 6.3: the hex-text formulas, the erratum, and the target for the compact
  recovery encoding.
- [Validators that fit in one FastPay certificate](2026-12-07-validators-per-fastpay-certificate.md): the certificate sizes of the compact certificate of Section 5.2.
- [#573](https://github.com/postfiatorg/postfiatl1v2/pull/573) (draft): Section 4.3 of
  the validator set size spec, the question which number limits the validator set.
