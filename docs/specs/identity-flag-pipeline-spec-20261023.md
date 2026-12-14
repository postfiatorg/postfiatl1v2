# Post Fiat identity eligibility

## 1. Settlement and authority

### 1.1 Scope and normative language

**Check the registry at settlement.** An active holder proves control with a fresh presentation. An offline recipient can receive a transfer if the registry already holds valid credentials for every required topic. Both paths use the latest revocations.

At `4c467cf3f`, the [Rust identity implementation](../../crates/consensus_cobalt/src/identity.rs) is a deterministic state machine evaluated locally against a trusted Post Fiat ledger snapshot. It does not provide consensus admission, ledger persistence, asset freezes, transfer limits or token transfer dispatch. Integrators are responsible for authenticated finality, storage and atomic dispatch.

Sections 1 through 4 govern conformance. A difference in the Rust implementation is a defect. **MUST** and **MUST NOT** indicate requirements. Section 5 and the appendices are informative. Operational advice appears in block quotes.

| Term | Meaning |
| --- | --- |
| Account | A ledger account bound to a holder DID. |
| Active DID | A DID that resolves successfully and has an `updated` timestamp no later than ledger time. |
| Active holder | A holder proving current control through a freshly challenged verifiable presentation. |
| Cached claims | Issuer-signed credentials admitted by a registry write and stored for later settlement checks. |
| Capability key | The key in a DID’s `capabilityInvocation` relationship. |
| Credential | A verifiable credential asserting one positive topic about a holder. |
| DID | A decentralized identifier under the `did:postfiat` method (§4). |
| Delegation | A registry grant assigning an agent role to a DID. |
| Holder | The subject DID bound to an account. |
| Identifier token | A lowercase string matching `[a-z0-9-]{1,64}`. This is the `<token>` in credential and presentation IDs. |
| Ledger time | Unix time from the trusted finalized snapshot. |
| Method ID | A versioned verification-method identifier such as `<did>#<relationship>-<version>`. |
| Policy | The complete set of topics required for settlement. |
| Status list | An issuer-published bitstring recording credential revocations. |
| Topic | The registry name of a required claim. |
| Trusted snapshot | DID state, registry policy, status lists and Unix time from one finalized ledger state. |

The caller MUST obtain the trusted snapshot independently of the holder or presenter.

### 1.2 Settlement decision

Only `Ok(())` satisfies the identity requirement. The caller MUST check again at settlement and apply asset freezes and transfer limits separately.

| Whose eligibility is being checked? | Required call | Evidence |
| --- | --- | --- |
| Holder proving current control | `is_verified(dids, account, vp, nonce, now)` | Fresh holder-signed presentation |
| Passive recipient | `is_eligible(dids, account, now)` | Signed credentials already admitted by a registry write |

Both paths require exactly one current credential for each topic in a nonempty policy. A passive recipient can go offline. If an issuer revokes a credential in the meantime, the next receipt fails even though the cached signature still verifies.

**Privacy.** Registry readers can link accounts, subject and issuer DIDs, topics, validity dates and revocation indices. Use opaque account identifiers. Account identifiers, topics and identifier tokens MUST NOT contain personal information. Keep presentations, names, addresses and source identity documents off the public ledger.

> **Owner availability.** Losing the owner’s capability key prevents new owner signatures. Existing grants and both settlement paths still work while the owner DID remains active. Deactivating that DID blocks both settlement paths and all agent writes until recovery. Trusted issuers can still publish revocations.

### 1.3 Check order and denial reasons

Return the first error. Each resolve step propagates `InvalidDid`, `NotFound` or `Deactivated`. Checking an active DID also returns `OutsideValidity` for a future document timestamp. Malformed JSON shape, topic or timestamp yields `InvalidDocument`. Malformed signatures yield `InvalidProof`. The following procedures use the same finalized snapshot and ledger time.

```text
is_verified
    check active owner
    require binding[account] == vp.holder                    else Unregistered
    require policy nonempty and matching credential count    else MissingClaim
    resolve holder, check VP shape and holder timestamp
    check current holder method, purpose, owner domain,
          account challenge and signature                   else InvalidProof
    return check_claims(vp.holder, vp.verifiableCredential)

is_eligible
    holder = binding[account]                               else Unregistered
    check active owner, then active holder
    claims = cache[account]                                 else MissingClaim
    return check_claims(holder, claims)

check_claims
    require policy nonempty and matching credential count    else MissingClaim
    start empty sets of seen topics and credential IDs
    for each credential in array order
        resolve holder, then issuer
        check VC shape, subject and distinct issuer          else InvalidDocument
        check validity interval and issuer timestamp        else OutsideValidity
        check current issuer method, purpose and signature  else InvalidProof
        require issuer trusted for topic                    else UntrustedIssuer
        read issuer status list                             else StatusUnavailable
        validate entry and index                            else InvalidDocument
        check list version and time                         else StatusUnavailable
        require revocation bit clear                        else Revoked
        require topic in policy and unseen                  else MissingClaim
        require credential ID unseen                        else MissingClaim
        record topic and credential ID
    return Ok(())
```

The active path checks cardinality before spending work on the holder signature. The shared procedure repeats that guard because passive reads and cache writes enter it directly.

## 2. Registry state and recovery

The [IdentityRegistry](../../crates/consensus_cobalt/src/identity/registry.rs) binds accounts to holder DIDs, defines required topics, assigns trusted issuers and stores status lists.

**Replay scope.** Use one registry per network and policy domain. The signatures bind the owner and sequence, but contain no separate registry instance ID. An independent clone with matching owner, sequence, keys and state can accept the same change. Integrators MUST isolate such deployments with distinct owner and guardian identities.

Initialize the registry with `IdentityRegistry::new(dids, owner, guardians, threshold)` from trusted genesis configuration. This constructor has no wire message.

Initialization resolves the owner before validating the threshold (`InvalidDocument` on failure). It then resolves each guardian in ascending DID byte order. A duplicate capability key returns `InvalidKey`. The owner and every guardian MUST have distinct capability keys.

Registry creation MUST select one owner, `N` guardian DIDs and a threshold `M` satisfying `2 ≤ M ≤ N ≤ 32`.

Initial account bindings, cached claims, required topics, trusted issuers, status lists and delegations are empty. The initial sequence is zero.

One global sequence covers ordinary registry writes, status publication and recovery. Every successful operation MUST use the next unsigned 64-bit sequence value. Failed operations MUST leave the sequence and registry state unchanged.

> **Concurrent writes.** Suppose the registry is at sequence 40. An issuer signs a revocation and guardians sign a recovery, both for 41. If the revocation executes first, recovery returns `Conflict`. The guardians must read the new state and sign for 42. If recovery wins, the issuer must sign again for the new owner and sequence. A stale signature cannot be repaired by changing the number. There is no reserved recovery sequence or batch mutation. A caller cannot infer a bound on recovery time under contention.

### 2.1 Signing a change

An ordinary change signs compact UTF-8 JSON with members in this exact order.

```json
{"owner":"<owner-did>","sequence":1,"method":"<method-id>","mutation":{"Bind":{"account":"<account>","did":"<holder-did>"}}}
```

Pass the detached signature as the separate `signature` argument to `apply(dids, change, signature, now)`. `owner` MUST name the current registry owner even when an agent or issuer signs. `method` MUST identify the signer’s current `capabilityInvocation` method. Registry signatures use `postfiat/identity/registry/v1`.

| Authority | Permitted operations |
| --- | --- |
| Owner | Every ordinary mutation except publishing as another issuer |
| Compliance agent | `Bind`, `Remove` and `Cache` |
| Issuer agent | `Trust` |
| Trusted issuer | `Publish` for its own DID |
| Recovery guardians | Replace the registry owner |

`Require` and `Delegate` require the owner. A delegated DID may hold both agent roles through separate grants. The owner and guardian DIDs cannot be enabled as agents. They can be trusted issuers because issuer trust is a separate permission. A signer publishing a status list always acts under its own issuer DID.

Each mutation is one JSON object keyed by its variant. The templates below show member order. Replace the angle-bracket placeholders and populate both array placeholders before signing. Empty claims and empty bitstrings fail admission.

```jsonl
{"Bind":{"account":"<account>","did":"<did>"}}
{"Cache":{"account":"<account>","claims":[]}}
{"Delegate":{"agent":"<did>","role":"Compliance","enabled":true}}
{"Publish":{"issuer":"<did>","valid_until":"<timestamp>","bits":[]}}
{"Remove":{"account":"<account>"}}
{"Require":{"topic":"<topic>","enabled":true}}
{"Trust":{"issuer":"<did>","topic":"<topic>","enabled":true}}
```

A role encodes as `"Compliance"` or `"Issuer"`. Byte arrays encode as arrays of decimal integers from 0 through 255. Account names contain 1 through 255 printable ASCII bytes excluding spaces. Topics MUST match `[a-z0-9-]{1,64}`.

### 2.2 Applying a change

Return the first error. Resolve DIDs as in §1.3. A failed signature check always returns `InvalidProof`.

1. Require the current owner and next sequence. A mismatch or overflow returns `Conflict`.
2. For `Publish`, select the named issuer. Otherwise check the active owner. If the method differs from the owner’s current capability method, take the DID before the first `#` and require the agent role in the authority table. A missing separator, missing grant or owner-only operation returns `InvalidProof` for that signer.
3. Resolve the selected signer. A method other than its current capability method or a future signer timestamp returns `InvalidProof`. Verify the signature.
4. Apply the table below and advance the sequence even for a successful no-op. Invalid account syntax on `Bind`, malformed topics and disallowed or future-dated agents on `Delegate` return `InvalidDocument`. A missing binding for `Cache` or `Remove` returns `Unregistered`. An issuer without a trusted topic on `Publish` returns `UntrustedIssuer`.

| Mutation | Required behavior |
| --- | --- |
| `Delegate` with `enabled: true` | Reject the owner or a guardian as the agent. Resolve the agent and require `agent.updated <= now`. Insert the `(agent, role)` grant. |
| `Delegate` with `enabled: false` | Remove the `(agent, role)` grant. An absent grant is a successful no-op. |
| `Cache` | Require an existing account binding. Run `check_claims` (§1.3) for the bound holder. Replace the account’s existing cache. |
| `Bind` | Validate the account syntax and resolve the holder DID. Remove any existing cache for the account. Insert or replace the account binding. |
| `Remove` | Require an existing binding. Remove the binding and its cache. |
| `Trust` with `enabled: true` | Resolve the issuer, validate the topic and add the topic to that issuer’s trusted topics. |
| `Trust` with `enabled: false` | Validate the topic and remove it. An absent topic is a successful no-op. The issuer need not resolve. |
| `Require` with `enabled: true` | Validate and add the topic. An existing topic is a successful no-op. |
| `Require` with `enabled: false` | Validate and remove the topic. An absent topic is a successful no-op. |
| `Publish` | Require the named issuer to have at least one trusted topic. Validate and replace that issuer’s status list. |

Disabling every trusted topic for an issuer leaves its stored status list in place. Credentials from that issuer remain untrusted. If the issuer is trusted again, the retained list continues to constrain later publication and verification under the rules below.

A `Publish` bitstring MUST contain exactly 16,384 bytes. `valid_until` MUST be a real UTC timestamp encoded as `YYYY-MM-DDTHH:MM:SSZ` and MUST be later than ledger time.

A malformed timestamp returns `InvalidDocument`. A wrong bitstring length or expiry at or before ledger time returns `StatusUnavailable`.

Store the ledger time, expiry, bits and issuer DID version. A later publication MUST preserve every previously set revocation bit. Clearing a set bit returns `Conflict`. Publishing with ledger time earlier than the prior list’s publication time also returns `Conflict`.

The 16,384 bytes give **131,072 positions per issuer**, numbered 0 through 131,071. Index 8 selects the high bit of byte 1. Index 131,072 returns `InvalidDocument`. Two credentials using the same index share a revocation decision. A set bit cannot be recycled by republishing, rotating issuer keys or removing and restoring trust. The registry supplies no second list ID or automatic index allocator.

### 2.3 Guardian recovery

Guardian membership and the threshold remain fixed for the registry’s lifetime. No registry mutation rotates, adds or removes guardians.

Call `recover(dids, successor, sequence, approvals, now)` with an array of `[guardianDID, signatureHex]` pairs. Each signature is detached.

Each approving guardian signs compact JSON for this positional array.

```text
[owner,sortedGuardianDids,M,successor,nextSequence]
```

Guardian DIDs appear in ascending byte order. Recovery signatures use the native ML-DSA-65 context `postfiat/identity/recovery/v1`.

Recovery uses the following exact check order.

```text
recover(dids, successor, requested_sequence, approvals, now)
    require checked_add(current sequence, 1) == Some(requested_sequence)
    require successor != current owner
    require successor is not a guardian
    require threshold <= len(approvals) <= number of guardians
        otherwise Conflict

    resolve successor
    require successor.updated <= now
        otherwise OutsideValidity

    used_capability_keys = { successor.capabilityInvocation key }
    bytes = recovery signing bytes

    for each (guardian_id, signature) in approval array order
        resolve guardian_id

        require guardian_id is a registered guardian
        require guardian capability key is not in used_capability_keys
        require guardian.updated <= now
            otherwise InvalidProof

        verify guardian signature over bytes
            failure returns InvalidProof

        add guardian capability key to used_capability_keys

    owner = successor
    clear every delegation
    clear every cached claim
    sequence = requested_sequence
    return Ok(())
```

Resolve the successor and each approver as in §1.3. Check every supplied signature, even after reaching the threshold. A guardian key rotation changes which key can approve without changing the signed array. Recovery requires no signature or live DID from the outgoing owner. It preserves bindings, trusted issuers, required topics and status lists.

> **Recovery planning.** Two of three guardians tolerate one permanent loss. Each guardian can rotate its own capability key while it retains control. Deactivation permanently removes its approval capacity. If fewer than `M` remain, recovery is impossible. After recovery restore delegations as needed and repopulate each passive recipient’s cache. Active holders need new presentations for the new owner domain.

### 2.4 Issuer rotation

Credential verification requires the issuer’s current `assertionMethod`, current key and current DID version. Status lists also record the issuer version that published them.

Consider a change from issuer version 7 to 8. Even retaining the same assertion key changes its method ID from `#assertionMethod-7` to `#assertionMethod-8`. The following results assume all unrelated checks pass.

| Credential presented or cached | Stored status list | Result for this claim |
| --- | --- | --- |
| Signed under version 7 | Either version | `InvalidProof` at the current issuer method check |
| Reissued under version 8 | Version 7 | `StatusUnavailable` |
| Reissued under version 8 | Current version 8 | `Revoked` if the bit is set, otherwise the claim passes |

The replacement list MUST preserve all previous revocation bits. An issuer change interrupts settlement for holders relying on that issuer. Another trusted issuer can satisfy the same topic with its own valid evidence. There is no overlap period for two versions of one DID.

> **Restoring service.** Publish the current list and reissue affected credentials. Test an active presentation with a new challenge. Replace each affected passive cache separately and check eligibility again. A valid active presentation never rewrites the passive cache.

## 3. Credentials## 3. Credentials, presentations and signing

[credential.rs](../../crates/consensus_cobalt/src/identity/credential.rs) defines a closed JSON profile of Verifiable Credentials Data Model v2.0.

Untrusted credentials and presentations MUST be parsed through the strict object decoders. Every level MUST use the named JSON object form. Parsers MUST reject missing fields, duplicate fields, unknown fields and positional-array representations. Verifiers MUST NOT fetch contexts, keys or status data on behalf of a presenter.

Both object types MUST encode `@context` as a one-element array containing this exact string.

```text
https://www.w3.org/ns/credentials/v2
```

### 3.1 Credentials and status

A verifiable credential (VC) uses the following member order for signing.

`@context, id, type, issuer, credentialSubject, validFrom, validUntil, credentialStatus, proof`

Nested member order is fixed.

| Object | Members in order |
| --- | --- |
| Subject | `id` |
| Status | `id, type, statusPurpose, statusListIndex, statusListCredential` |
| VC proof | `type, verificationMethod, proofPurpose, proofValue` |

The credential `id` MUST equal `<issuer>#vc-<token>`. Its `type` MUST equal `["VerifiableCredential","urn:postfiat:claim:<topic>"]`. Tokens and topics MUST match `[a-z0-9-]{1,64}`.

`credentialSubject.id` MUST equal the holder DID. The issuer MUST differ from the holder. The issuer proof MUST use its current `assertionMethod`.

The validity rule is `validFrom <= ledger time < validUntil`. Dates MUST be real UTC calendar timestamps in `YYYY-MM-DDTHH:MM:SSZ` form.

`credentialStatus` MUST use type `BitstringStatusListEntry` and purpose `revocation`. `statusListCredential` MUST equal `<issuer>/revocations`. Its `id` MUST equal `<issuer>/revocations#<index>`. The index MUST be a canonical unsigned decimal string in the range 0 through 131,071.

The verifier MUST read the current list from the trusted snapshot. It MUST NOT accept a list supplied by the presenter. The list contains exactly 16,384 bytes using [W3C bit ordering](https://www.w3.org/TR/vc-bitstring-status-list/#bitstring-encoding). Index zero is the most significant bit of byte zero. Index `i` is revoked when the following expression is nonzero.

```text
bits[i / 8] & (0x80 >> (i % 8))
```

A list is usable only when `publication time <= ledger time < valid_until` and its stored issuer version equals the issuer’s current DID version.

### 3.2 Presentations and challenges

A verifiable presentation (VP) uses signing member order `@context, id, type, holder, verifiableCredential, proof`. Presentation proof members use this order.

`type, verificationMethod, proofPurpose, domain, challenge, proofValue`

The presentation `id` MUST equal `<holder>#vp-<token>`. Its `type` MUST equal `["VerifiablePresentation"]`. The holder signs the complete presentation, including every embedded credential, with its current `authentication` key. The proof domain MUST equal the registry owner DID.

The verifier MUST supply a fresh 32-byte nonce. The challenge is the lowercase SHA3-384 hexadecimal digest of the UTF-8 bytes of `postfiat/identity/challenge/v1`, one zero byte and compact JSON for `[account,nonceBytes]`. The `challenge` proof field contains that 96-character lowercase hexadecimal string.

The caller MUST bind the nonce to the intended action, expire it and consume it atomically with that action.

### 3.3 Reference vector and signed fixture

To test the challenge hash alone, use the fictional account label `alice` and nonce bytes 0 through 31. The first line is the JSON input after the domain separator. The second is the expected digest.

```text
["alice",[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31]]
8aa7f56610b09f3549571cf5e0dbc4d0426ae1b47c79be81e97ebcb1cfae6918995c523d58d6ad94bf59260f57e2e79e
```

The [complete signed VP](../../crates/consensus_cobalt/src/identity/example-presentation.json) is a separate fixture. It contains one signed `kyb` credential and uses the following test inputs.

| Input | Value |
| --- | --- |
| Account | `validator-42` |
| Nonce | 32 bytes, each with decimal value 77 |
| Ledger time | `2026-01-01T00:00:00Z` |
| Status index | `9` |

The fixture passes when status index 9 is clear. Index 9 maps to bit `0x40` in byte 1. Setting that bit revokes the credential. All example keys, account labels and nonces are for tests only.

The [conformance tests](../../crates/consensus_cobalt/src/identity/tests.rs) reproduce the challenge digest and signed VP byte for byte. They also exercise credentials, presentations, recovery and cached-recipient revocation.

### 3.4 Signature encoding

Use compact UTF-8 JSON with the member orders in §§2–4. Omit whitespace outside strings, including any final newline. Use decimal integers without leading zeros and encode byte arrays as JSON arrays. Escape quotes and backslashes with a backslash. Encode backspace, tab, newline, form feed and carriage return as `\b`, `\t`, `\n`, `\f` and `\r`. Encode other control characters below U+0020 as lowercase `\u00xx`. Preserve other UTF-8 characters without normalization or optional escapes. DID, recovery and registry signatures are detached. Encode signatures as lowercase hex. Signatures use the native ML-DSA-65 context API.

VC and VP proofs use type `urn:postfiat:ml-dsa-65-proof:v1`. `proofValue` is lowercase hexadecimal. Signing clears only the outer `proofValue` to `""`. Embedded credential signatures remain unchanged.

| Object | Proof purpose or context |
| --- | --- |
| DID change | `postfiat/identity/did/v1` |
| Recovery | `postfiat/identity/recovery/v1` |
| Registry change | `postfiat/identity/registry/v1` |
| VC | `postfiat/identity/credential/v1`, purpose `assertionMethod` |
| VP | `postfiat/identity/presentation/v1`, purpose `authentication` |

## 4. The `did:postfiat` method

A DID has form `did:postfiat:<network>:<digest>`. Network names match `[a-z0-9-]{1,64}`. The digest is 96 lowercase hexadecimal characters.

Genesis hashing uses SHA3-384 over the UTF-8 bytes of `postfiat/identity/genesis/v1`, one zero byte and compact JSON for `Keys`. Key members appear in order `authentication, assertionMethod, capabilityInvocation`. Each value is a byte array containing a distinct valid ML-DSA-65 public key.

[did.rs](../../crates/consensus_cobalt/src/identity/did.rs) defines DID processing. A `DidChange` uses member order `id, previous_version, updated, keys`. The `updated` string MUST encode ledger time as `YYYY-MM-DDTHH:MM:SSZ` and MUST NOT move backwards.

Creation uses `previous_version` zero, all three keys and a capability signature. It creates version one only when the computed DID matches and no document or tombstone already exists.

An update supplies the exact current version and is signed by the current capability key. Replacement keys replace all three relationships and increment the version. Old method IDs immediately lose authority.

Null `keys` deactivates the DID. Deactivation creates an irreversible tombstone. Resolution then returns a null document with `deactivated: true` metadata.

### Reading a resolution result

`DidRegistry::resolve` matches the configured network and lowercase digest exactly. It performs no case folding or percent decoding. A path, query or fragment appended to the bare DID returns `InvalidDid`. Resolve the bare DID first, then compare the complete method ID against the relationship in the document. The registry offers no general DID URL dereferencer.

| `DidRegistry::resolution` field | Active DID | Tombstone |
| --- | --- | --- |
| `didResolutionMetadata` | Empty object | `error` is `notFound` |
| `didDocument` | `id` and `controller` equal the DID, with three methods and their references | JSON null |
| `didDocumentMetadata` | `created`, `updated`, decimal string `versionId`, `deactivated: false` | Retains dates and final version with `deactivated: true` |

Malformed and unknown DIDs also return a null document, with empty document metadata and respectively `invalidDid` or `notFound` in resolution metadata. The internal `resolve` call distinguishes `Deactivated` from `NotFound`.

`Document::did_json` emits a `verificationMethod` array. Each object has `id` equal to `<did>#<relationship>-<version>`, type `PostFiatMlDsa65VerificationKey`, the DID as controller and `publicKeyMultibase` equal to `f` followed by lowercase base16. Each relationship is a one-element array referencing its method ID.

DID state, registry state, status lists and ledger time MUST come from the same finalized snapshot. Historical verification requires replay through the target block. The DID method provides no recovery key or off-ledger reset.

## 5. Standards mapping

| Source | Post Fiat profile boundary | Outside this profile |
| --- | --- | --- |
| [DID Core](https://www.w3.org/TR/did-core/) | Versioned DID lifecycle, verification relationships and Post Fiat resolution output | Finalized storage and transaction ordering |
| [VC Data Model v2.0](https://www.w3.org/TR/vc-data-model-2.0/) | Closed credential and presentation shapes, validity checks, issuer proofs and holder proofs | Interoperability with proof suites outside this profile |
| [Bitstring Status List](https://www.w3.org/TR/vc-bitstring-status-list/) | Status entry shape, W3C bit ordering and native signed list publication through registry changes | Distribution mechanisms outside the trusted snapshot |
| [FIPS 204](https://csrc.nist.gov/pubs/fips/204/final) and [FIPS 202](https://csrc.nist.gov/pubs/fips/202/final) | ML-DSA-65, SHA3-384 and the Post Fiat domain and context encodings defined here | Cryptographic provider integration |
| [ERC-3643](https://eips.ethereum.org/EIPS/eip-3643) | Account binding, issuer permissions and required claim topics | Token controls, freezes, limits and transfer dispatch |

### What a token integration must supply

ERC-3643 separates holder verification from transfer compliance. Here `Bind` associates an account with a subject, `Trust` permits an issuer for a topic, and `Require` sets the common policy. A successful `Cache` stores evidence. It does not reserve a future permission. A transfer simulation can pass and settlement can fail if a revocation intervenes. The caller must repeat §1.2 against the settlement snapshot, check independent token rules and couple any challenge consumption to the authorized action. No country field, compliance callback or token balance update follows from either Rust predicate.

Guardian recovery replaces the registry owner. It cannot recover a lost holder key. Rebinding an account to another DID deletes its cache and supplies no proof of identity continuity. The caller must establish that continuity separately. Changes of method ID and version are observable on resolution. Monitoring successive finalized states and alerting on unexpected changes are caller responsibilities.

See [registry.rs](../../crates/consensus_cobalt/src/identity/registry.rs) and [tests.rs](../../crates/consensus_cobalt/src/identity/tests.rs), especially `issuer_rotation_requires_reissue_and_fresh_status_and_owner_must_stay_active`, `passive_cache_observes_revocation_without_a_presentation` and `scoped_agent_and_threshold_recovery`.

## Appendix A. Shadow review history

The October 2026 [advisory experiment](../archive/identity-flag-pipeline-20261023.md) asked a model to flag validator candidates for human review. “Shadow” means the review ran separately from the admission decision. A clear flag could never substitute for a signed credential. Missing evidence left the candidate pending. No flag can change a binding, grant a role or satisfy either check in §1.2.

The [benchmark README](../../benchmarks/ai-governance/identity-flag-20261023/README.md) describes the fixtures, four-run comparison and reproduction commands. Its references to the original pipeline and Appendix A concern the archived experiment.

## Appendix B. Standards and scope

- [DID Core v1.0](https://www.w3.org/TR/did-core/) provides the resolution and relationship vocabulary used in §4. The method and ML-DSA key type are local to this profile.
- [Verifiable Credentials Data Model v2.0](https://www.w3.org/TR/vc-data-model-2.0/) distinguishes issuer claims from holder presentations. Section 3 fixes the specific encoding and proofs accepted here.
- [ERC-3643](https://eips.ethereum.org/EIPS/eip-3643) supplies the regulated-token comparison in §5. The registry alone cannot implement transfer compliance.
