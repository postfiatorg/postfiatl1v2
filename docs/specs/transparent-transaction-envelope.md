# Transparent Transaction Envelope v1

**Implementation reference.** A `transparent_transfer` moves native PFT between ordered accounts. **A rejected transfer can burn the full fee and consume the
sequence without paying the recipient.**

## Wallet procedure

1. **Resolve authority (§2).** Load the intended genesis and current account. Check the signing key, appointment and epoch. Normalize both addresses before signing.
2. **Reserve a sequence (§4).** For a single payment use the committed sequence plus one. Check outstanding signatures first. Local removal cannot revoke them.
3. **Build the message (§3).** Reject unknown fields locally. Omit both the Orchard binding and any inapplicable intent. For a memo-required payee use `payment_v2`.
4. **Set the fee (§5).** Start at one atom, compute the floor from the encoded lengths and rebuild after each change until the fee covers the floor. Show the full fee at risk and
   require explicit approval for any excess.
5. **Authorize (sections 2–3).** Confirm chain, genesis, version, parties, amount, fee and sequence from the typed message. Sign M in the selected context and verify locally.
6. **Submit and reconcile (sections 4–5).** Compute the correct ID and submit the signed envelope. Wait for the committed receipt. Check the code, burn, balance and sequence
   before releasing a dependent payment.

## 1. Scope and trust boundary

**Option D** separates a stable root identity from a replaceable spending key. An **appointment** records which everyday key may spend. Its **epoch** is the appointment number
(§2). A **fee claim** is the separate debit after a failed payment. Its receipt code starts with `tec_` (§5). A **lane** is a processing path with its own authorization and
ordering rules.

| Path | Unit of authorization and ordering | Implementation |
| --- | --- | --- |
| Ordered account transfer | One sender, one destination, one exact next sequence. The node applies each input to the state left by its predecessors. | `crates/node/src/execution_actions.rs:428-517` |
| Other ordered operations | Memo payments, assets including bridge operations, swaps, lane operations, escrows, NFTs and DEX offers have distinct payloads. Governance has its own batch. None extends the transfer field list. | `crates/node/src/execution_actions.rs:463-488`, `crates/node/src/execution_actions.rs:534-655`, `crates/node/src/execution_actions.rs:1753-1772` |
| FastPay owned coins | A single owner can authorize spends of independent object versions without allocating consecutive transfer sequences. Validators reserve inputs before returning votes. Certificate checks cover the owner, committee, recovery domain and quorum. | `crates/node/src/fastpay_recovery_node.rs:2707-2738`, `crates/execution/src/owned_transfer_recovery.rs:797-853`, `crates/execution/src/owned_transfer.rs:933-961` |

“Consensusless” describes obtaining FastPay votes without first ordering each payment in an L1 block. A node can hold an unanchored certificate and check its eligibility against
the current window and on-chain record of reserved input versions. Local apply takes a lock. Independent authorization does not guarantee concurrent writes, permanent settlement
or automatic routing of transfers. See `crates/node/src/fastpay_recovery_node.rs:3472-3538` and the ordered confirmation path in `crates/node/src/execution_actions.rs:345-377`.

Threats include ambiguous presentation, cross-chain replay, conflicting signatures and state changes after admission. Assume trusted genesis, certified order, secure keys and
sound cryptography. The envelope cannot guarantee inclusion or confirm a recipient's human identity.

## 2. Hashes, addresses and signing authority

Let `⧺` concatenate bytes, `00` denote one zero byte, `hex` encode lower ASCII hex without a prefix, and `BE32` and `BE64` encode unsigned big-endian integers of four and eight
bytes. Quoted strings denote UTF-8 bytes. `H(d,x) = SHA3-384(d ⧺ 00 ⧺ x)` returns 48 bytes, or 96 hex digits. `hash_hex` is `hex(H(d,x))`. The zero separator is significant
(`crates/crypto_provider/src/lib.rs:241-266`).

Compute `genesis_hash` as `hex(H("postfiat.genesis.v1", G))` where `G` is the result of serializing the typed genesis with `serde_json::to_string_pretty` and appending LF. Hashing
the input file verbatim can give a different value. See `crates/types/src/core_chain.rs:977-981` and `crates/execution/src/tx_hashing.rs:80-85`.

### Address grammar

| Profile | Canonical signed address | Derivation from raw public key `K` |
| --- | --- | --- |
| Legacy | `^pf[0-9a-f]{40}$` | `"pf" ⧺ hex(H("postfiat.address.v1", K)[0..20])` for the ML-DSA-65 key |
| Option D root account | `^pf[0-9a-f]{64}$` | `"pf" ⧺ hex(C("postfiat.address.v2" ⧺ 00 ⧺ "SLH-DSA-SHA2-256s" ⧺ 00 ⧺ K)[0..32])` for the 64-byte root key |

`C` is the genesis-selected raw digest, SHA3-384 or SHA-384. It adds no separator of its own. Rotation of an everyday key leaves the root-derived address intact. See
`crates/crypto_provider/src/address.rs:27-36`, `crates/crypto_provider/src/lib.rs:241-255`, `crates/types/src/root_accounts/address.rs:6-64` and
`crates/execution/src/root_accounts.rs:115-150`.

For display, let S be the lowercase ASCII hex suffix without `pf`. Compute `Q = SHA3-256(D ⧺ 00 ⧺ S)` with D equal to `postfiat.address.checksum.v1` for legacy or
`postfiat.address.checksum.v2` for root. Uppercase each letter whose corresponding nibble in Q is at least eight, high nibble first. For the legacy fixture Q starts with `f40b`,
so the fourth character in `857c` becomes uppercase. Human input parsers accept lowercase or the exact checksum spelling. Keep `pf` lowercase and normalize **before** signing.
Legacy signed validation distinguishes malformed `invalid_recipient_address`, wrong `invalid_recipient_checksum` and valid mixed-case `noncanonical_recipient_address`. Root
destination validation returns `invalid_recipient_address` for any noncanonical form. See `crates/crypto_provider/src/address.rs:86-95`,
`crates/crypto_provider/src/address.rs:122-206`, `crates/types/src/root_accounts/address.rs:65-105` and `crates/execution/src/recipient_format.rs:102-137`.

### Which key signs

The byte counts are decoded lengths. ML-DSA uses [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) and SLH-DSA uses [FIPS 205](https://csrc.nist.gov/pubs/fips/205/final). The
provider fixes names, sizes and verification dispatch in `crates/crypto_provider/src/signature.rs:30-50`, `crates/crypto_provider/src/signature.rs:468-531` and
`crates/crypto_provider/src/signature/tests.rs:27-55`.

| Role | Exact algorithm ID | Key / signature bytes | Context |
| --- | --- | ---: | --- |
| Legacy spend | `ML-DSA-65` | 1,952 / 3,309 | `TX_SIGNATURE_CONTEXT` = `postfiat-l1-v2/tx/v1` |
| Root control | `SLH-DSA-SHA2-256s` | 64 / 29,792 | `TX_SIGNATURE_CONTEXT` for the control signature |
| Everyday spend | `ML-DSA-87` | 2,592 / 4,627 | `"postfiat.account.everyday.v1/" ⧺ BE64(epoch)` |
| Everyday successor | `SLH-DSA-SHAKE-256s` | 64 / 29,792 | Same everyday context, subject to retirement and activation |

The default genesis selection is ML-DSA-65. Option D requires `new-devnet-accounts` and a configured `genesis.root_account_hash`. A build lacking the feature refuses root genesis.
Root genesis requires a validator profile, independent governance roster and state commitment v2. Ordinary transfers then use everyday schemes. The root authorizes controls
separately. A transfer carries one signature. The root parameter set is **256s**. See `crates/types/src/core_chain.rs:780-824`, `crates/execution/src/entrypoints.rs:177-184`,
`crates/types/src/root_accounts.rs:10-34`, `crates/crypto_provider/src/signature.rs:64-87` and `crates/crypto_provider/src/lib.rs:25-28`.

- Legacy verification derives the sender address from the supplied key and verifies the exact message under the transaction context. Any existing ledger key must also match
  (`crates/execution/src/entrypoints.rs:307-318`, `crates/execution/src/entrypoints.rs:599-611`).
- Root controls check the root derivation and any stored root key, current epoch, independent everyday key and appointment consent. Consent uses
  `postfiat.account.appointment.consent.v1`. The appointment increments the epoch with checked arithmetic (`crates/execution/src/entrypoints.rs:293-304`,
  `crates/execution/src/root_accounts.rs:9-108`, `crates/types/src/root_accounts.rs:59`, `crates/types/src/transactions_mempool_receipts.rs:4082-4089`).
- Everyday verification looks up `from`. The declared chain hash and nonzero epoch must match genesis and the current appointment. The scheme and key must match the appointment
  and account. The transfer adds no lane suffix to the context. At the retirement cutoff ML-DSA-87 ceases to qualify. The successor also needs a matching effective schedule. See
  `crates/execution/src/entrypoints.rs:205-225`, `crates/execution/src/entrypoints.rs:252-292` and `crates/types/src/market_nav_asset_types.rs:3972-3981`.

## 3. Envelope and canonical bytes

### Schema

`SignedTransfer` contains `unsigned: UnsignedTransfer` and the three outer strings below. All other rows are inside `unsigned`. Structural failures produce `bad_transfer_envelope`
at execution. The table gives subsequent checks for well-formed values. See `crates/types/src/transactions_mempool_receipts.rs:1-117` and
`crates/execution/src/entrypoints.rs:459-629`.

| Field | Rust type | Rule and rejection |
| --- | --- | --- |
| `chain_id` | `String` | Text equal to genesis or `wrong_chain` |
| `genesis_hash` | `String` | 96 lowercase hex digits matching the digest in §2 or `wrong_genesis` |
| `protocol_version` | `u32` | Nonzero and equal to genesis or `wrong_protocol_version` for a nonzero mismatch |
| `address_namespace` | `String` | `postfiat.address.v1` in both profiles or `wrong_address_namespace` |
| `transaction_kind` | `String` | `transparent_transfer` or `wrong_transaction_kind` |
| `signature_algorithm_id` | `String` | Exact allowed ID or `unsupported_signature_algorithm` |
| `from` | `String` | Text bound to the signer per §2 or `sender_mismatch` |
| `to` | `String` | Text subject to the destination checks in §4 |
| `amount` | `u64` | Positive native atoms or `zero_amount` |
| `fee` | `u64` | Declared atoms at least the computed floor or `fee_too_low` |
| `sequence` | `u64` | Exactly stored sequence plus one or `bad_sequence`, exhausted counter gives `sequence_overflow` |
| `orchard_deposit_binding` | `Option<String>` | Absent for ordinary transfers. Present requires 96 lowercase hex digits and a dedicated funding path or `orchard_deposit_binding_unexpected` |
| `everyday_intent` | `Option<EverydayIntent>` | Feature-gated `{chain_hash, epoch: u64}`. Appointment mismatch gives `sender_mismatch` |
| Outer `algorithm_id` | `String` | Text equal to signed algorithm ID or `signature_algorithm_mismatch` |
| Outer `public_key_hex` | `String` | Even nonempty lowercase hex within key cap, decoded key per §2 |
| Outer `signature_hex` | `String` | Even nonempty lowercase hex within signature cap, decoded signature per §2 |

Text fields are 1–256 UTF-8 bytes, unchanged by Rust `trim()` and free of control characters. Hex uses only `[0-9a-f]`. The key and signature caps in characters are respectively
`max(4096, 2 × largest allowed key size)` and `max(8192, 2 × largest allowed signature size)`. These are shape limits. Verification still requires the selected scheme's exact
sizes. See `crates/types/src/transactions_validation_helpers.rs:12-30`, `crates/types/src/transactions_validation_helpers.rs:422-431`,
`crates/types/src/transactions_validation_helpers.rs:449-466`, `crates/types/src/core_chain.rs:13-17` and `crates/types/src/core_chain.rs:287-307`.

For canonical root senders, `SignedTransfer::validate` selects caps for the declared everyday scheme. Block execution uses the profile allowlist across both everyday schemes
(`crates/types/src/core_chain.rs:1582-1592`, `crates/execution/src/entrypoints.rs:177-184`).

### JSON transport

Use `{"unsigned":{…},"algorithm_id":"ML-DSA-87","public_key_hex":"…","signature_hex":"…"}` for the everyday example in §7, replacing the ellipses with its inner fields and
lowercase hex. Encode integers as JSON numbers without losing precision. Omit absent options. The derived decoder also accepts `null` as absence and skips `everyday_intent`
entirely without the feature. Within the intent, `chain_hash` is exactly `"SHA3-384"` or `"SHA-384"`. The namespace string identifies the transfer schema, while the address
derivation domain selects how to hash a key. Changing the former to v2 breaks the equality check in §4.

### Signing message M

Render the following template in order. Replace braces with the field value, using unsigned decimal without padding for integers. Use literal UTF-8, no BOM, one LF after every
line including `sequence`, and no blank line. The implementation formats values directly (`crates/types/src/transactions_mempool_receipts.rs:57-80`).

```text
postfiat.transfer.v1
chain_id={chain_id}
genesis_hash={genesis_hash}
protocol_version={protocol_version}
address_namespace={address_namespace}
transaction_kind={transaction_kind}
signature_algorithm_id={signature_algorithm_id}
from={from}
to={to}
amount={amount}
fee={fee}
sequence={sequence}
```

Append the following suffixes in order, without any other delimiters.

1. If bound, append `"postfiat.transfer.orchard-deposit-binding.v1" ⧺ 00`, the 96 ASCII digits and LF. Only atomic Orchard funding to `FEE_COLLECTOR_ADDRESS` passes the binding
   gate. A standalone submission cannot consume this authorization (`crates/types/src/transactions_mempool_receipts.rs:17-30`, `crates/execution/src/entrypoints.rs:375-388`,
   `crates/execution/src/entrypoints.rs:532-543`).
2. Define `E = "postfiat.everyday.intent.v2" ⧺ 00 ⧺ tag ⧺ BE64(epoch)`, with one byte `0x00` for `SHA3-384` and `0x01` for `SHA-384`. Append `E` only for a present, nondefault
   everyday intent. Omitted intent on an everyday transfer means `(SHA3-384, 1)`. Explicit default produces the same bytes. Outside the everyday branch the intent must be absent
   after decoding. See `crates/types/src/root_accounts/address.rs:171-202` and `crates/execution/src/entrypoints.rs:253-267`.

Sign **M itself** in the context from §2 (`crates/execution/src/entrypoints.rs:594-597`).

### Transaction identity

`transfer_tx_id` uses the everyday branch only when all its conditions below hold. Every other input takes the legacy branch. Falling back does not authorize an invalid
transaction (`crates/execution/src/tx_hashing.rs:1-15`).

**Legacy and fallback.** Append exactly these three LF-terminated lines to M, with no extra LF before `algorithm`. Use the outer strings as written. The result `B` gives
`tx_id = hex(H("postfiat.tx_id.v1", B))`.

```text
algorithm={algorithm_id}
public_key={public_key_hex}
signature={signature_hex}
```

**Everyday.** With the feature enabled, a canonical root source, a built everyday algorithm and nonzero epoch, use the following construction when the length fits `u32`. The fixed
`0x09` domain byte precedes the label. Only `BE32` encodes the length.

```text
I     = E ⧺ algorithm_id ⧺ 00 ⧺ M
tx_id = hex(C(0x09 ⧺ "postfiat.tx-intent.v2" ⧺ BE32(len(I)) ⧺ I))
```

| Everyday intent | Suffix of M | Prefix of I |
| --- | --- | --- |
| Omitted or explicit `{"chain_hash":"SHA3-384","epoch":1}` | Empty | Default E |
| Any other valid appointment | E | Same E, so I contains E twice |

The intent ID excludes the signature and public key. The appointment supplies key binding during verification. See `crates/types/src/root_accounts/address.rs:6-42` and
`crates/types/src/root_accounts/address.rs:204-218`.

Fixed labels, integer rendering, forbidden control characters and canonical hex prevent a validated field from injecting another LF-delimited line. An interior `=` remains data.
JSON spacing, member order and equivalent escapes disappear during decoding. The outer and unsigned structs lack `deny_unknown_fields`, while `EverydayIntent` has it. Extra JSON
members can therefore be unsigned and ignored. Never display them as authorized instructions. A new valid signature for the same legacy M changes B and normally changes the ID. An
ID alone proves neither signature validity nor uniqueness of economic intent. Execution computes it even before shape validation (`crates/execution/src/entrypoints.rs:459-463`).

## 4. From submission to ordered execution

### Local admission

The JSON endpoint caps input at 128 KiB before `serde_json::from_str`. Admission validates the envelope, checks destination syntax even before the legacy execution gate, checks
the chain domain and enforces pending limits. A pending ID or pending `(from, sequence)` returns `AlreadyExists`. See `crates/node/src/lifecycle_queries.rs:16`,
`crates/node/src/mempool_proposals.rs:128-140` and `crates/node/src/mempool_proposals.rs:243-308`.

The node prechecks fee, sender, sequence and affordability against a view including pending transfers. It executes on a clone, refuses a failed dry run, checks state growth and
later pending families, then appends the entry. Admission itself charges nothing. Pruning skips committed IDs and retains transfers that still execute successfully. It cannot
invalidate another copy of an outstanding signature. See `crates/node/src/mempool_proposals.rs:309-394`, `crates/node/src/mempool_proposals.rs:1555-1574` and
`crates/node/src/mempool_proposals.rs:4010-4026`.

### Batch admission and resource limits

The ordinary pool caps pending entries at 1,024 overall and 64 per sender. A pending atomic swap also blocks that sender. Selection skips committed IDs, respects byte limits and
selects only accepted transfer dry runs (`crates/node/src/lifecycle_queries.rs:13-14`, `crates/node/src/admission_snapshot.rs:296-309`,
`crates/node/src/mempool_proposals.rs:3209-3238`, `crates/node/src/mempool_proposals.rs:4366-4408`).

For a transfer-only batch, bound the count at 1,024 and the compact JSON tuple `[chain_id,genesis_hash,protocol_version,transactions]` at 1 MiB. Its payload hash under
`postfiat.mempool.payload.v2` binds the decoded, reserialized envelopes including witnesses. Unknown RPC fields do not propagate into that tuple. The batch ID binds domain,
payload hash and count. Shape and domain checks alone establish no signature validity (`crates/mempool_dag/src/lib.rs:10-11`, `crates/mempool_dag/src/lib.rs:686-697`,
`crates/mempool_dag/src/lib.rs:1330-1374`, `crates/mempool_dag/src/lib.rs:1608-1635`).

For root accounts the default verification budget is 4,096 units. A transfer reserves two checks at one unit each for ML-DSA-87 or 128 each for the successor. For transfers alone with no external work, two
control slots reserve 4 × 128 units and 128 KiB each. This leaves 4,096 − 2 × 512 = 3,072 units and 1,024 − 2 × 128 = 768 KiB. These weights budget admission work. Actual
verification counts can differ (`crates/types/src/root_accounts.rs:54-68`, `crates/mempool_dag/src/lib.rs:360-380`, `crates/mempool_dag/src/lib.rs:535-559`,
`crates/mempool_dag/src/lib.rs:601-616`).

Even ignoring all other fields, 1,048,576 / 10,522 permits at most 99 valid-width legacy key/signature pairs. The root regular byte budget permits at most 54 ML-DSA-87 pairs or 13
successor pairs. These bounds apply to homogeneous batches. `check_pre_execution_budget` also counts all transaction families before the pruning clone or signature work, including malformed entries. The execution boundary also sums account key and signature hex lengths against 1 MiB before decoding, including both swap legs. FastLane filings keep their separate bounds. A failed attempt consumes its slot and reserved verification units. A bad signature never authorizes a debit. Existing batch byte limits and the conservative two-check root reservation remain in force even when verification work is reused.

`execute_transparent_input` encloses execution and fee claim in `with_transaction_verification` (`crates/execution/src/verification.rs`). At most two exact tuples of scheme, key, context, signing bytes and signature share the pure verification result, including failure. Each message is at most 1 MiB and key and signature widths must match the scheme. Larger or malformed entries bypass reuse. Scope ends on return or unwind. Ledger-dependent authorization, sequence, reserve and fee checks run again. No caller-supplied receipt or prior mempool check can authorize spending.

### Block order and first failure

Legacy order is transfers, payments, assets, swaps, primary lane operations, escrows, NFTs and offers. Root accounts use a stable sort into three phases. Key replacements and
eligible guard edits run first, then other root operations, then everyday operations. A guard edit enabling protection or tightening a spending limit can use earmarked protection
fees. For direct confirmations or eligible edits, the node stages the ledger until the final budget check passes. See `crates/node/src/execution_actions.rs:186-223`,
`crates/node/src/execution_actions.rs:285-380`, `crates/node/src/execution_actions.rs:428-488` and `crates/types/src/transactions_mempool_receipts.rs:4553-4571`.

For each transfer run `execute_transfer_with_compatibility`, then `claim_rejected_transfer_fee` on its receipt. Carry the resulting state and receipt forward
(`crates/node/src/execution_actions.rs:491-517`). The heightless `execute_transfer` helper alone omits this composition (`crates/execution/src/entrypoints.rs:367-373`).

Stop at the first failure. Skip rows for other profiles. **Free** means no state change. **Conditional** means the claim can succeed only after all §5 rechecks. The recipient
precheck runs only for a structurally valid envelope. Before legacy activation, replay may accept a destination that local admission rejects
(`crates/execution/src/recipient_format_execution_tests.rs:60-99`). Root format is mandatory even when the legacy gate is off.

| Check in execution order | Base rejection | Fee | Source |
| --- | --- | --- | --- |
| 1. Envelope shape | `bad_transfer_envelope` | Free | `crates/execution/src/entrypoints.rs:461-463` |
| 2. Active legacy recipient format | §2 recipient codes | Conditional | `crates/execution/src/entrypoints.rs:420-427` |
| 3. Root recipient format, always | `invalid_recipient_address` | Free | `crates/execution/src/entrypoints.rs:464-470` |
| 4. Chain ID | `wrong_chain` | Free | `crates/execution/src/entrypoints.rs:472-481` |
| 5. Genesis digest | `wrong_genesis` | Free | `crates/execution/src/entrypoints.rs:483-493` |
| 6. Protocol version | `wrong_protocol_version` | Free | `crates/execution/src/entrypoints.rs:495-504` |
| 7. Current appointment and intent | `sender_mismatch` | Free | `crates/execution/src/entrypoints.rs:506-509` |
| 8. Address namespace | `wrong_address_namespace` | Free | `crates/execution/src/entrypoints.rs:510-519` |
| 9. Transaction kind | `wrong_transaction_kind` | Free | `crates/execution/src/entrypoints.rs:521-530` |
| 10. Standalone deposit binding | `orchard_deposit_binding_unexpected` | Free | `crates/execution/src/entrypoints.rs:532-543` |
| 11. Allowed signed scheme | `unsupported_signature_algorithm` | Free | `crates/execution/src/entrypoints.rs:545-550` |
| 12. Outer scheme equality | `signature_algorithm_mismatch` | Free | `crates/execution/src/entrypoints.rs:552-558` |
| 13. Positive amount | `zero_amount` | Conditional | `crates/execution/src/entrypoints.rs:560-562` |
| 14. Minimum fee | `fee_too_low` | Free | `crates/execution/src/entrypoints.rs:564-579` |
| 15. Key decoding | `bad_public_key` | Free | `crates/execution/src/entrypoints.rs:581-586` |
| 16. Signature decoding | `bad_signature` | Free | `crates/execution/src/entrypoints.rs:587-592` |
| 17. Root profile account exists | `sender_mismatch` | Free | `crates/execution/src/entrypoints.rs:283-285` |
| 18. Everyday scheme active | `everyday_scheme_retired` | Free | `crates/execution/src/entrypoints.rs:286-291` |
| 19. Appointed key and scheme or legacy address match | `sender_mismatch` | Free | `crates/execution/src/entrypoints.rs:205-223`, `crates/execution/src/entrypoints.rs:307-309` |
| 20. Signature verifies | `bad_signature` | Free | `crates/execution/src/entrypoints.rs:224-225`, `crates/execution/src/entrypoints.rs:310-317` |
| 21. Sender exists | `missing_sender` | Free | `crates/execution/src/entrypoints.rs:599-601` |
| 22. Stored key absent or equal | `sender_key_mismatch` | Free | `crates/execution/src/entrypoints.rs:603-611` |
| 23. Next sequence representable | `sequence_overflow` | Free | `crates/execution/src/entrypoints.rs:613-619` |
| 24. `sequence == stored + 1` | `bad_sequence` | Free | `crates/execution/src/entrypoints.rs:620-629` |
| 25. Destination memo policy | `destination_memo_required` | Conditional | `crates/execution/src/entrypoints.rs:631-647`, `crates/execution/src/rejected_fee_claim.rs:52-74` |
| 26. Checked amount plus fee | `amount_overflow` | Conditional | `crates/execution/src/entrypoints.rs:649-652` |
| 27. Gross debit affordable, including self | `insufficient_funds` | Conditional | `crates/execution/src/entrypoints.rs:654-660` |
| 28. Recipient credit fits | `balance_overflow` | Conditional | `crates/execution/src/entrypoints.rs:662-684` |
| 29. Final sender reserve | `below_account_reserve` | Conditional | `crates/execution/src/entrypoints.rs:686-701` |
| 30. Distinct recipient reserve | `below_account_reserve` | Conditional | `crates/execution/src/entrypoints.rs:703-716` |
| 31. Sender available for mutation | `missing_sender` | Free | `crates/execution/src/entrypoints.rs:718-724` |
| 32. Root spending meter | See meter below | Free | `crates/execution/src/entrypoints.rs:725-727` |

Given a correct domain, a missing account with a canonical root address and everyday algorithm fails row 7 because no appointment exists. Row 17 also covers a noncanonical source
that skipped appointment lookup (`crates/execution/src/entrypoints.rs:253-267`). Rows 15–16 describe decode errors. Wrong decoded lengths can pass shape validation and fail later
during authorization.

**Memo policy.** Transfers carry neither flags nor memo. Once active, the recipient's `flags & 0x00000001 != 0` yields `destination_memo_required` because the memo count is zero.
A separate `payment_v2` can carry up to four memos totaling at most 512 decoded bytes (`crates/types/src/account_owned_asset_types.rs:4-21`,
`crates/types/src/account_owned_asset_types.rs:489-491`, `crates/types/src/transactions_mempool_receipts.rs:160-196`, `crates/types/src/core_chain.rs:308-312`).

**Meter and commit.** Root spending uses the gross debit. Usage resets each `floor((height-1)/width)` window, default width 100. Failures include `missing_account_authority`,
`bad_guard_height`, `guard_meter_overflow` and `guard_limit_exceeded` (`crates/execution/src/entrypoints.rs:346-365`, `crates/types/src/root_accounts.rs:113-131`). After all
checks, bind any unset key, debit, advance the sequence and set the recipient balance. Use zero as the prior balance for a new recipient or the post-debit balance for self. New
accounts start at sequence zero (`crates/execution/src/entrypoints.rs:662-684`, `crates/execution/src/entrypoints.rs:728-743`,
`crates/types/src/account_owned_asset_types.rs:478-491`).

## 5. Fee law, receipts and conservation

For a validated transfer let `len` count bytes, including hex characters as transmitted. All monetary values are integer atoms.

```text
W = len(M) + len(algorithm_id) + len(public_key_hex) + len(signature_hex)
X = 10 if to != from and to has no account, otherwise 0
V = 128 for SLH-DSA-SHAKE-256s, otherwise 0
minimum_fee = max(1, ceil(W / 512)) + V + X
```

Use saturating fee arithmetic. Exclude JSON overhead and the labels in B. The fee's own decimal digits affect W. Recompute after choosing the fee. The account reserve is 10 except
at the historical collector address, where it is zero. X prices state expansion separately from that reserve. See `crates/execution/src/fees_offer_planning.rs:1-43`,
`crates/execution/src/entrypoints.rs:139-154`, `crates/types/src/root_accounts.rs:54` and `crates/execution/src/issued_asset_ledger_helpers.rs:1958-1967`.

The congestion multiplier has minimum and maximum **1×**. `transparent_fee_floor` uses the same integer ceiling for transfers and PaymentV2. At 512 and 513 bytes the byte components are one and two atoms. Add the scheme charge and then the ledger-dependent expansion charge with saturation. Local occupancy can delay inclusion but cannot alter replay pricing. The signed fee bounds a successful charge or a fee claim. Excess goes to the burn, with no priority guarantee.

### When a rejection costs money

Recipient, memo and fee-claim gates require a configured activation height and `h >= activation`. The transparent block wrapper selects governance's
`rejected_tx_fee_v2_activation_height()` for the claim gate. Do not infer activation on a particular network from this specification
(`crates/execution/src/nft_escrow_asset_execution.rs:1452-1481`, `crates/node/src/execution_actions.rs:901-907`, `crates/node/src/execution_actions.rs:935-936`).

Successes and existing `tec_*` receipts pass through unchanged. For a conditional failure the claim checks the original state again. Require active claims, valid envelope and
intent, no Orchard binding, correct domain and scheme, verified signature, matching payer key, next sequence and sufficient fee. Paying the fee alone must preserve reserve and fit
the root meter. Any failed check leaves the rejection free.

The claim rechecks root destinations only. It skips the amount and memo tests. On success bind an unset key, meter the fee if applicable, debit and burn it, advance the sequence
and return `tec_<original code>` with `accepted = false`. Guard exclusions include `guard_requires_root`, `guard_limit_exceeded`, `guard_meter_overflow` and `bad_guard_height`.
See `crates/execution/src/rejected_fee_claim.rs:26-50`, `crates/execution/src/rejected_fee_claim.rs:101-206`, `crates/execution/src/rejected_fee_claim.rs:230-308` and
`crates/execution/src/entrypoints.rs:2166-2170`.

### Reconciliation

Write `A` for amount and `F` for the declared fee, including any excess over the minimum. These deltas follow from the writes in §4 and §5.

| Final receipt | Sender balance | Other recipient | Sender sequence | `fee_charged` = `fee_burned` |
| --- | ---: | ---: | ---: | ---: |
| `accepted`, distinct accounts | −(A + F) | +A | +1 | F |
| `accepted`, self | −F | — | +1 | F |
| `tec_*` | −F | 0 | +1 | F |
| Other rejection | 0 | 0 | 0 | 0 |

A claim creates no destination account even if its floor included X. Neither success nor claim credits a validator, proposer or collector with F. Read `tx_id`, `code` and
`message` as strings, `accepted` as a Boolean, and `fee_charged`, `fee_burned`, `minimum_fee`, `account_reserve` and `state_expansion_fee` as u64. Default rejection fee fields are
zero, and some branches also report policy values. Reconcile `fee_burned` directly, never by inferring it from `minimum_fee` or `accepted`. See
`crates/types/src/transactions_mempool_receipts.rs:6935-6975`, `crates/types/src/transactions_mempool_receipts.rs:7026-7040` and
`crates/types/src/transactions_mempool_receipts.rs:7096-7110`.

**Worked example.** Assume a valid next signature, an existing distinct recipient, a satisfied floor, no guard refusal and active claims. With 100 atoms, sequence 7 and F = 32,
sending 50 leaves 18 and advances to 8. Sending 80 instead yields `tec_insufficient_funds`, leaves 68 and advances to 8. Starting with 41 makes the same failure free because 41 −
32 falls below reserve. Sequence stays 7. A replay of either consumed sequence fails even if the legacy signature and ID change.

At block replay, require `live_after = live_before − Σ receipt.fee_burned` using checked `u128` arithmetic over all receipts. Live supply spans custody domains including accounts,
escrows, offers, owned coins, lane reserves, external lane remainders and shielded state. The keyed account contribution includes protection fees when present
(`crates/node/src/block_replay_wallet.rs:3867-3899`, `crates/types/src/keyed_ledger/identity.rs:59-71`, `crates/node/src/block_replay_wallet.rs:4158-4198`,
`crates/node/src/keyed_ledger/certified.rs:345-357`).

`burned_fee_total` is a reporting aggregate. Start with the checkpoint's cumulative native burn or zero without a checkpoint. Add retained receipt burns excluding IDs pending
pruning. Fail on missing checkpoint burn, checked addition overflow or conversion overflow to `u64`. No transfer writes a shared reward pool or cumulative metrics key
(`crates/node/src/lifecycle_queries.rs:2922-2949`, `crates/node/src/rpc_dispatch.rs:2878`).

## 6. How nodes verify a keyed ledger commit

The keyed profile stores account rows in a persistent vector. A parent clone shares the underlying collection until mutation and tracks edits in a journal. Replay repeats
execution work without eagerly copying every account (`crates/types/src/lib.rs:45-52`, `crates/types/src/market_nav_asset_types.rs:3816-3817`,
`crates/types/src/keyed_ledger/tracked.rs:1-3`, `crates/types/src/keyed_ledger/tracked.rs:127-141`).

1. Account record identity is the address bytes. On the keyed path the node re-executes against a cloned parent and compares ledger changes, other domains, batch ID, height and
   receipts with the proposed journal. It previews the wrapped root and preflights evidence before producing redo (`crates/types/src/keyed_ledger/identity.rs:59-62`,
   `crates/node/src/keyed_ledger/runtime.rs:1031-1122`).
2. With the ledger engine configured, the node omits the monolithic ledger value and commits domain state, receipts and redo through transactional storage. The 256 MiB
   `MAX_CURRENT_STATE_BYTES` limit applies to individual redb current-state values such as the legacy ledger blob. The keyed engine uses separate staging budgets
   (`crates/storage/src/transactional.rs:98`, `crates/storage/src/transactional.rs:4421-4454`, `crates/node/src/storage_commit.rs:3002-3053`).
3. Engine staging validates identity, next height, parent, prior commitment, root schedule and budgets. For repeated keys keep the final edit. Reject distinct keys mapping to one
   path. When due, the signed root must equal the tree digest wrapped with chain, genesis and version (`crates/state_engine/src/codec.rs:92-112`,
   `crates/state_engine/src/codec.rs:119-174`, `crates/state_engine/src/codec.rs:339-350`).
4. Publish the new view after journal sync and any witness advance. A matching nonzero tip retry with identical evidence checks readiness without advancing again. A stopped writer
   requires reconciliation. Redo links the two durability steps. Recovery can compare evidence, changes and receipts with the verified block
   (`crates/state_engine/src/store.rs:1109-1145`, `crates/state_engine/src/store.rs:1180-1223`, `crates/node/src/keyed_ledger/runtime.rs:39-80`,
   `crates/node/src/keyed_ledger/runtime.rs:361-403`).

The node sets `due: true` for this keyed block and compares the combined state root to the certified header (`crates/node/src/keyed_ledger/certified.rs:415-449`). When installing
a committed suffix, an exact block and archive match permits reuse of the prepared result. Otherwise the node executes again. It compares receipt occurrences at that height before
submitting to the engine (`crates/node/src/keyed_ledger/runtime.rs:679-747`).

## 7. Reproduction and assurance

### Canonical fixture

The following public fixture uses consecutive byte values. Never fund this account. The synthetic `to` fails the current recipient grammar. Use the printed genesis digest directly. The Rust test
derives it using the fixture chain and validator count (`crates/types/src/core_chain.rs:717-773`). Both optional suffixes are absent. The wallet iterates its fee estimate, signs
with fixed randomness and verifies the result (`crates/node/src/block_replay_wallet.rs:5037-5152`). The assertions are in
`crates/node/src/tests/helpers_orchard_transfer_escrow.rs:5325-5392`.

```text
validator_count = 5
account_index = 0
fixture input = bytes 0 through 31 in ascending order
signature randomness = the same bytes in descending order
```

To reproduce the key, take the first 32 bytes of H with domain `postfiat.wallet.seed.v1` and compact JSON
`["postfiat.wallet.seed.v1","ML-DSA-65","postfiat-vector-test",0,"transparent-spend","{lowercase hex of fixture input}"]` as input. Use those bytes for ML-DSA-65 key generation and the
descending bytes above for signing randomness (`crates/node/src/storage_commit.rs:40-69`, `crates/node/src/lifecycle_queries.rs:19-21`,
`crates/crypto_provider/src/lib.rs:79-85`, `crates/crypto_provider/src/lib.rs:105-117`). Expected M is 408 bytes including the last LF.

```text
postfiat.transfer.v1
chain_id=postfiat-vector-test
genesis_hash=aa450fa2d12a9d10e290266df634b9319d8805450a85bedcbd4d72ec9dbbc7c4d4cca350a3202bf1e58ee01b4dbca732
protocol_version=1
address_namespace=postfiat.address.v1
transaction_kind=transparent_transfer
signature_algorithm_id=ML-DSA-65
from=pf857c81edb95af1d64262ed6c0fdcf3ef7aff56fe
to=pfvectortestrecipient000000000000000001
amount=17
fee=32
sequence=1
```

W = 408 + 9 + 3,904 + 6,618 = 10,939. The wallet assumes creation, so 22 quanta plus 10 yields 32. The signing hash is `hex(H("postfiat.wallet_test_vector.signing_bytes.v1", M))`.

```text
SHA3-384(raw key) = 02823eb255dc20c83f43588e1a7d0a7731b8b4db587d54aa0042c83842b6f2b1989df6cfb56a332c15f664eba4267296
SHA3-384(raw signature) = 18029c12ce1aef11a3c15514d5a72337b53dc65a15df8a2f743207ffb31576d202ef0e1db4e2c66b13e259613d5286b9
transfer_signing_hash = b7ded680cf9ee025253aa8dcedde3b1e090f5853ea681fb240cf8579b5e4de8cf665df97e231d0d565ff91c37dc84189
tx_id = 99991ac80058445af49c45ace67bdc837fcd0dff85f4a15aae3ec05640fc9db1a2ae2270ec4653ec5aa59b262e59c764
```

### Option D everyday vector

This synthetic encoding example exercises sections 2–3 independently of a running chain. It uses a placeholder genesis digest, so it makes no admission or appointment claim. Use
SHA-384 and derive the two root addresses from the ascending byte ranges `00..3f` and `40..7f` inclusive. Use FIPS 204 ML-DSA-87 with key seed `00..1f` and signing randomness
`1f..00`. The complete `unsigned` object is

```json
{"everyday_intent":{"chain_hash":"SHA-384","epoch":2},"chain_id":"vector-d",
 "genesis_hash":"000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000",
 "protocol_version":1,"address_namespace":"postfiat.address.v1","transaction_kind":"transparent_transfer",
 "signature_algorithm_id":"ML-DSA-87",
 "from":"pf3a0038e4445346bc99542119cea6f02958d59b39b139a444c6f361cc71cedadc",
 "to":"pff419a3a64ae2724a171ea723f4f3cbb0539b580a4810761e95f3c563e1b008dc",
 "amount":17,"fee":30,"sequence":1}
```

Append E after the template's final LF. M has 484 bytes. I has 531 bytes (`BE32 = 00000213`). For an existing destination W = 484 + 9 + 5,184 + 9,254 = 14,931, so the floor is 30.
The following hex digests use raw SHA-384. The ID includes the framing from §3.

```text
E       = 706f7374666961742e65766572796461792e696e74656e742e763200010000000000000002
context = 706f7374666961742e6163636f756e742e65766572796461792e76312f0000000000000002
C(M)    = 613618b8db994f6c7245041573b200bd14c8bc144e6b409b9d70a8b07239ac262142f500e21219e5057bca4b5df9f6b3
C(key)  = 57a8bdb8699c4db011830200874c10c134673783ba0a2b166bd32f1e780328162b7a84e6dcb43709b1851efbf9fd34ea
C(sig)  = 7da5b66347920063387c2c90187089af94877148ece4cabcc920b4780867832c2b25d79b0eecf9f2c8440b32e7140053
tx_id   = c6ab698b14a3febf37b2fa00801423cbdb218ac4109dd58945431ae209f661db227478e8ebe67049d214274f02f6f986
```

### Lean 4 and executable checks

The account governance model treats signature and consent validity as inputs. Its results are conditional on the modeled checks and successful steps.

| Lean theorem | What follows | Source |
| --- | --- | --- |
| `appoint_requires_valid_root_signature_and_consent`, `everyday_key_cannot_self_appoint` | Appointment requires root scheme and key, valid signature, consent, independent key and current epoch. An everyday signer cannot appoint itself. | `formal/lean/account-gov-v1/AccountGovV1/Safety.lean:1216-1238` |
| `applyCheckEverydaySpend_ok` | A successful spend checks authority, uses the exact next sequence and installs the resulting meter. | `formal/lean/account-gov-v1/AccountGovV1/Safety.lean:470-486` |
| `steps_preserves_valid`, `single_active_everyday_key_per_account` | Successful traces preserve validity from valid state. Valid histories have at most one active epoch at a height. | `formal/lean/account-gov-v1/AccountGovV1/Safety.lean:1036-1042`, `formal/lean/account-gov-v1/AccountGovV1/Safety.lean:1185-1191` |
| `revoked_epoch_cannot_authorize_tx` | Revocation, epoch zero or a mismatched claimed epoch prevents ordinary authorization. | `formal/lean/account-gov-v1/AccountGovV1/Safety.lean:1126-1135` |

The transfer fuzz target calls the base executor. It checks ID, rejection immutability, accepted deltas, supply, unique addresses and legacy key derivation. Its rejection
invariant stops before the block fee claim. The separate mempool target exercises pending sequences (`crates/fuzz_harness/src/main.rs:835-914`,
`crates/fuzz_harness/src/main.rs:976-1057`, `crates/fuzz_harness/src/main.rs:1839-1949`). For claim boundaries see
`crates/execution/src/rejected_fee_claim_execution_tests.rs:191-377` and `crates/execution/src/rejected_fee_claim_execution_tests.rs:678-750`. For malformed fields, hex caps,
wrong key lengths and cross-scheme rejection see `crates/types/src/tests.rs:975-1098` and `crates/crypto_provider/src/signature/tests.rs:321-465`.

## 8. Design trade-offs against the reference literature

### Ethereum Yellow Paper

[Wood, sections 4–6, 9 and Appendices B and F](https://ethereum.github.io/yellowpaper/paper.pdf) separates transaction encoding, sender recovery, intrinsic cost and EVM execution.
Sections 2–5 give the checks for explicit PQ keys. Retaining LF framing preserves signed history. Canonical hex and delimiter exclusion protect field boundaries. Reconcile legacy
authorizations by chain, sender and sequence as well as ID.

The native dispatch gives an institutional signer a finite set of operations to review. Transfers have no recipient bytecode, contract reentrancy or caller-selected instruction
loops to meter with gas. Other operations need specific bounds, such as the DEX scan budget of 64 crosses plus 64 ineligible skips (`crates/types/src/core_chain.rs:276-280`). The
price is less programmability.

Burning F makes the maximum charge explicit and removes the direct proposer payoff from inducing a rejection. Charging a bad signature or stale sequence would let a third party
drain fees by forgery or replay. The node screens local candidates (§4), but a separately supplied batch goes through reference checks and ordered execution
(`crates/node/src/mempool_proposals.rs:5532-5545`, `crates/node/src/mempool_proposals.rs:5585-5616`). Limits bound work per batch. They cannot recoup every failed verification or
dynamically clear congestion.

### Sui object ownership

[Sui's object model](https://docs.sui.io/concepts/object-model) identifies resources by ID, ownership and version. FastPay applies that insight to coins. Distinct inputs can
progress independently even for one owner. Duplicate, unknown, stale or foreign inputs fail. Native outputs plus fee must balance native inputs in a native transfer
(`crates/execution/src/owned_transfer.rs:933-961`, `crates/execution/src/owned_transfer.rs:990-1004`). FastPay v3 signs the lock preimage and lock ID. That preimage binds the
input IDs and versions, outputs, fee, validity window and optional `owner_key_epoch` (`crates/types/src/fastpay_recovery_types.rs:2040-2073`,
`crates/execution/src/owned_transfer_recovery.rs:22-29`). These fields belong to the owned order.

**Authenticated inputs.** The Python wallet includes one reserved signed memo in new v3 transfers and unwraps. Type is lowercase hex of ASCII `postfiat.fastpay.inputs.v1`, format empty, data the lowercase SHA3-384 digest of that ASCII string, a zero byte, input count and each ledger object in input order. Encode each object as ID, version, owner public key hex, one presence byte (0 or 1), optional owner address, value and asset. Integers and UTF-8 byte lengths are LE64. Prefix every text field by its byte length. The 48-byte aggregate covers every input without changing lock identity for fencing by ID and version. It consumes one of four memo slots and contributes to signed weight.

Owner and validator signatures cover the memo through the lock preimage. `input_commitment::check` recomputes it before consumption in `prepare_fastpay_transfer` and `prepare_fastpay_unwrap` and at recovery reveal. Reject duplicate tags, noncanonical encodings and mismatches. Genesis `fastpay_require_input_commitment = true` requires it for v3 from the first block. Omission defaults to false for historical chains. A supplied commitment is still checked. A compatible client update is required before selecting the strict profile. Existing genesis files are unchanged. This proves agreement with the referenced state, without a causal history proof.

For shared settlement one sequence ties XRPL-style fee claims, flags and memo checks to a single audit trail. A wallet can pipeline contiguous orders against the pending view
(§4). If sequence 8 fails free, 9 cannot execute. If 8 pays a claim, 9 becomes eligible even though the intended payment failed. Stop dependent payouts until reconciling the
effect. Independent coins help only on the owned path.

Hex doubles the raw key and signature size. W prices that cost, and the batch cap also counts JSON overhead. Moving to BCS would require versioning and historical decoding. The
flat creation charge plus reserve discourages dust accounts but does not track future key storage or provide a storage rebate (§5).

### Block-STM

[Gelashvili et al., PPoPP 2023](https://arxiv.org/pdf/2203.06871) preserve preset serial semantics through speculation, validation and re-execution. Post Fiat evaluates the preset
order sequentially (§4). Eligible independent payments can use FastPay (§1). On L1 a prior transfer can create the destination, changing X, or a first-phase edit can invalidate
the signer before the debit. Block-STM can discover these dependencies dynamically. Direct execution trades parallelism on disjoint keys for a smaller correctness obligation. Each
input has one predecessor state and one observable receipt, with no speculative retries. The cost of a conflict is waiting for earlier work. Summing burns from receipts creates no
shared ledger write (§5).

PQ verification is a candidate for parallel work. The signature benchmark and whole-transfer loop measure different workloads and cannot establish that verification dominates
production blocks (`crates/bench_harness/src/main.rs:87-127`, `crates/bench_harness/src/main.rs:273-300`). Admission checks do not replace inline block verification. An identical claim check can reuse the execution result within the same call. Parallel key hashing in `crates/state_engine/src/codec.rs:96-111` occurs during state staging. Even the optional prepared ML-DSA-65 key cache still verifies each
message (`crates/crypto_provider/src/lib.rs:134-148`, `crates/crypto_provider/src/lib.rs:217-233`).

## 9. Open Code Gaps

| Boundary | Remaining limitation and consequence |
| --- | --- |
| Transfer lifetime and replacement (§3–§4) | No signed TTL, expiry or ordinary same-sequence fee bump. Local pruning cannot revoke a valid signature. Check the committed sequence and outstanding authorizations before resubmission. |
| Encoding and identity (§3) | JSON has no unique spelling or uniform closed schema. Legacy IDs vary with the witness. Preserve v1 bytes and version any incompatible framing or identity change. |
| Verification throughput (§4, §8) | No separate batch of verified transfer signatures feeds ordered apply. Any future precheck must bind scheme, context, key, M and signature, then recheck live appointments, retirement, balances and first-error precedence in order. |
| Pricing (§5, §8) | No congestion adjustment or transfer-funded inclusion reward. The full signed fee is at risk on a claim, including excess over the floor. |
| Proof coverage (§7) | The pinned `formal/lean` tree contains neither `execution-ledger` nor `crypto-provider`. The account model supplies no Rust refinement proof for parsing, PQ verification, transfer conservation, fee claims or durable publication. |

For the byte-level root derivation and restart rules, see [ledger state by key](ledger-state-by-key-v1.md). For the appointment rules, see [signing authority](signatures-multischeme-v1.md).

## What a rejected transaction commits

A rejected status alone is insufficient to reconstruct the account. In
`crates/execution/src/rejected_fee_claim.rs`, `claim_rejected_transfer_fee`
rechecks the sender and transaction before allowing the separate debit.
`rejection_code_is_fee_claimable` and `apply_fee_claim_debit` separate eligibility
from mutation. Compare the receipt and the next sequence against the same parent.

| Case | Observable effect | Test in `crates/execution/src/rejected_fee_claim_execution_tests.rs` |
| --- | --- | --- |
| Claimable effect failure after activation with a valid, funded sender | The payment fails, the fee burns and the sequence advances. | `post_activation_effect_rejection_claims_fee_burns_it_and_consumes_sequence` |
| Invalid authentication, sequence or fee | The rejected transfer earns no fee claim. | `post_activation_authentication_sequence_and_fee_failures_are_never_charged` |

The second class can still consume validation work. Rechecking a claim and replaying
a certified block are separate costs. The signing digest, transaction ID, receipt and
post-state root answer different questions. None measures verification cost or
constitutes a storage rebate, an expiration instruction or a scheduler guarantee.

## Appendix: Academic Literature & Standards

1. [Block-STM: Scaling Blockchain Execution by Turning Ordering Curse to a Performance Blessing](https://arxiv.org/pdf/2203.06871) — Rati Gelashvili, Alexander Spiegelman, Zhuolun Xiang, George Danezis, Zekun Li, Dahlia Malkhi, Yu Xia, Runtian Zhou (2023).
2. [Ethereum Yellow Paper: A Secure Decentralised Generalised Transaction Ledger](https://ethereum.github.io/yellowpaper/paper.pdf) — Gavin Wood (2024).
3. [Sui Object Model & Ownership Semantics](https://docs.sui.io/concepts/object-model) — Mysten Labs (2024).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Parallel execution must reproduce the prescribed serial order. | The keyed verifier re-executes against the parent and checks the result. | `crates/node/src/keyed_ledger/certified.rs` · `execute`, `verify_with_genesis_hash` | A speculative read-set validator, conflict retries and wait-free scheduling are SPEC ONLY / NOT YET IMPLEMENTED on this path. |
| 2. State transition rules distinguish invalid input from charged execution. | A gated rejection can burn the offered fee and consume sequence. | `crates/execution/src/rejected_fee_claim.rs` · `claim_rejected_transfer_fee`, `fee_claimed_receipt` | No gas refund, proposer tip or equivalence to EVM revert semantics. Hex transport and repeated checks still cost work. |
| 3. Owned mutations depend on authenticated object identity and version. | FastPay validates referenced versions and ownership against ledger state. | `crates/execution/src/owned_transfer.rs` · `fastpay_input_owned` and `crates/execution/src/owned_transfer_recovery.rs` · `validate_owned_transfer_v3_admission_with_fee_v1` | Legacy orders may omit the aggregate digest. Causal history is outside the commitment. Ordered account transfers still use sender sequence. |
