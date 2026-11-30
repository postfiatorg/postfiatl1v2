# Two-key validator receipt v1

30 November 2026. Offline proof of control, not admission or a live account
binding. No validator store, RPC, Task Node account or consensus state changes.

## Existing identity and compatibility

The identity body is **exactly** `GenesisIdentityReceiptBodyV1` from
`crates/types/src/genesis_registry.rs`: version 1, decoded 33-byte old master
key, 1952-byte ML-DSA-65 public key, chain ID, genesis-round ID, deadline ledger
hash/sequence and expiry close time. Its deterministic CBOR and
`receipt_hash()` (the registry's `identity_receipt_digest`) are unchanged.
All round/deadline/expiry fields remain required; never invent launch values.
An operator cannot finalize this receipt before those inputs are chosen.

The account/date requested for onboarding are **additional signed context**,
not new fields silently inserted into the frozen eight-field genesis body.
This document defines a detached, text-signable envelope around that body.
It is NOT the two binary signature messages described in the earlier
[genesis launch specification §3.2](../architecture/l1v2-testnet-genesis-and-launch-spec.md#32-identity-bridge-fork-key--l1v2-key).
That shadow-only format and its hashes are not changed or claimed as accepted
by these commands. A future admission consumer must explicitly select this
envelope and separately enforce the frozen round, deadline and uniqueness.

## Exact signed bytes

Let `B` be the existing eight-field canonical CBOR body. Let
`H = SHA-256(uint16_be(24) || ASCII("L1V2_IDENTITY_RECEIPT_V1") || B)`;
the length is the domain's actual byte length (use the existing
`receipt_hash()` implementation, not a JSON hash).
Let `C` be deterministic CBOR `[bstr(H), tstr(tasknode_account), tstr(issued_at)]`
using definite lengths and shortest integer/length encodings. The **same**
message `M` for both signatures is:

```text
ASCII("L1V2_IDENTITY_RECEIPT_V1:") || ASCII(lowercase_hex(C))
```

There is no trailing newline, NUL, hex decoding of M, JSON serialization,
Unicode normalization or implicit signing prefix. Version, chain, both keys
and all genesis fields are bound through H; account/date are bound through C.
The complete envelope's stable `receipt_id` is lowercase hex SHA-256(M), not
H. H alone does not bind the account/date. Signatures are excluded from the
ID, so re-signing an unchanged statement is the same statement.

- Old Ed25519 key: sign the **raw M bytes**, producing a 64-byte signature.
- Old secp256k1 key: ECDSA over the **first 32 bytes of SHA-512(M)**, strict DER,
  low-S, exactly as `validator-keys sign` emits. No SHA-256 substitution.
- New key: pure ML-DSA-65 over M, with FIPS 204 context
  `postfiat-l1-v2/validator-two-key-receipt/v1`, producing 3309 bytes.
  The maker verifies the old signature before signing with the new key.

Source checked: [`validator-keys` at 4c0fb75](https://github.com/ripple/validator-keys-tool/blob/4c0fb75eec9601c711645998c904507e87e910ae/src/ValidatorKeys.cpp#L250)
passes its argument bytes to [`libxrpl 3.2.0 sign`](https://github.com/XRPLF/rippled/blob/3.2.0/src/libxrpl/protocol/SecretKey.cpp#L209)
and prints signature hex. It signs with the master, not the delegated hot key.
Task Node's [`validator-identity.js at 0c15d27`](https://github.com/postfiatorg/tasknode/blob/0c15d2780aa1bba18146958b30cc172ea0a2604d/server/validator-identity.js)
uses the same node-public decoding and old-signature rules. Its expiring
`pf-tasknode:...` challenge, authenticated account check and active-key
uniqueness remain separate: this receipt is not that challenge, and its
account label alone is not proof of access to a Task Node account.

## JSON and refusal rules

The closed JSON object has exactly `schema`, `body`, `old_signature_hex` and
`new_signature_hex`. `schema` is `postfiat.validator_two_key_receipt.v1`.
`body` has exactly these required fields:

| Field | Value / bound |
| --- | --- |
| `domain` | `L1V2_IDENTITY_RECEIPT_V1` |
| `version` | integer 1 |
| `chain_id` | nonempty UTF-8, at most 256 bytes; exact caller-supplied chain |
| `old_master_public_key` | canonical XRPL node-public base58check, token 28, 33 bytes: ED+Ed25519 or compressed 02/03+secp256k1 |
| `new_mldsa_public_key_hex` | exactly 3904 lowercase hex characters |
| `tasknode_account` | empty, or at most 256 ASCII letters/digits/underscore/hyphen/colon/dot; no trimming |
| `issued_at` | valid Gregorian `YYYY-MM-DD`, years 0001–9999; a signed claim, not a trusted clock |
| `genesis_round_id` | existing nonempty UTF-8 field, at most 256 bytes |
| `deadline_ledger_hash_hex` | exactly 64 lowercase hex characters |
| `deadline_ledger_seq` | integer 1 through 2^62 |
| `expiry_close_time` | integer 1 through 2^62, in the old chain's close-time units |

The two signature fields are hex without a prefix; upper/lowercase are accepted
for compatibility with validator-keys output. No unknown or duplicate JSON
fields, floats for integers, trailing JSON, bad checksums/tokens/points, weak
Ed25519 keys, malformed/non-low-S DER, wrong lengths, invalid signatures,
wrong domain/version, or mismatch with the checker's independently supplied
chain/master identity is accepted. Input receipt/body files are bounded to
32 KiB; signature input to 256 bytes; new-key files to 1 MiB and private regular
files (0600/0400). Duplicate/unknown CLI options are refused. No overwrite.

Checking is offline and does not establish that a master key is registered,
not revoked, or still held by the historical operator. It does not establish
that a deadline ledger is finalized or the receipt was submitted on time.
The registry/admission consumer must check those facts against its own pinned
history, not values supplied solely by the receipt. A valid signature proves
key control, not legal identity or that keys were never shared.

## Operator commands

Generate new keys with the existing `operator-onboarding-keygen` command;
keep its private `--validator-key-file` on the new signing machine. Put the
public `hot_public_key_hex` in `body.json` as `new_mldsa_public_key_hex`, along
with the operator's old nH... master public key and the fields above. A complete
body and complete receipt for each old-key algorithm are in
[vectors/validator-two-key-receipt-v1.json](vectors/validator-two-key-receipt-v1.json).
**All vector identities are disposable test identities, never operator keys.**

```bash
# Public inputs only; this prints the exact string to sign.
postfiat-node validator-receipt-make --body-file body.json --print-signing-message
# On the OLD machine, sign that exact single line with the existing tool:
validator-keys --keyfile /secure/validator-keys.json sign 'EXACT_PRINTED_MESSAGE' > old-signature.txt
# Transfer only that public signature back to the new signing machine.
postfiat-node validator-receipt-make --body-file body.json \
  --new-key-file new-validator.json --validator-id follower-1 \
  --old-signature-file old-signature.txt --out receipt.json
# The verifier supplies these expectations from its own trusted record:
postfiat-node validator-receipt-check --receipt-file receipt.json \
  --expected-chain-id CHAIN_ID --expected-old-public-key OLD_MASTER_NH_KEY
```

Make/check print JSON on success (`accepted: true`); refusals have a named
reason on stderr and a nonzero exit. Message-printing mode prints only M and
one display newline (do not sign that newline). No production option imports
an old secret or signs as an old key. The new-key file is the existing
`ValidatorKeyFile` format; `--validator-id` selects exactly one ML-DSA-65 record.

A second receipt does not revoke the first. Identical signed fields deduplicate
by `receipt_id`; a different new key/account/round/date is a different statement.
Consumers must reject conflicting mappings for the same old key in a given
admission scope and enforce new-key uniqueness. There is no last-write-wins,
rotation, revocation or on-chain registration in these offline commands.

## Shared tests

`cargo test -p postfiat-node --lib validator_receipt --locked` reads the shared
vector file and checks exact messages, existing identity digests and outcomes.
`scripts/test-validator-receipt-vectors.py --node PATH` runs the same vectors
through the public command. Tests also exercise make/check with fresh keys,
closed parsing, output no-clobber, and signature refusal before new-key access.
No test secret is stored in the vector file.
