# Validator networking v1

## 1. What does a successful check tell you?

A validator receives a request to vote. The payload hash matches. **Can it vote?** It still needs to know who sent the request, whether that peer belongs to this round and whether the proposal passes consensus checks. Each check answers a different question.

| Question | Where to look | What passing establishes |
| --- | --- | --- |
| Where should the request go? | Topology and roster (§2) | The route for each signing ID |
| Did I receive the expected bytes? | Frame (§3) | The payload, length and chain domain agree with the supplied frame |
| Who sent them? | Envelope or session (§4) | A signature or a protected connection binds the request to a registered key |
| Can the node process it now? | Listener (§5) | The request fits the current byte, time and concurrency limits |
| Has it already taken effect? | Operation history (§6) | The handler can distinguish a repeat from a conflicting action where it keeps durable evidence |

**CODE at `384b0bf2c`.** The network library constructs peer lists, hashes messages and simulates delivery faults. The node opens TCP connections and verifies requests. Consensus decides whether to sign or apply a block. The networking component is cataloged as **LIVE**. The traffic choices below depend on the build, genesis and local settings. This document does not attest to the settings of any running fleet.

**Trust boundary.** The node relies on correctly provisioned genesis, endpoint files, validator keys and governance history. Assume that traffic can be observed, changed, delayed or replayed. Even a registered validator can send bad proposals or remain silent. A signed request can be readable on the wire. An encrypted request can arrive twice after reconnect. Neither a socket count nor a successful handshake establishes quorum.

## 2. Find the right peer

### R1. Build the address list

The **domain** is the chain ID, genesis hash and protocol version. The builder, framer and verifier require a chain ID that remains nonempty after trimming, a genesis hash of exactly 96 lowercase hexadecimal characters and a nonzero unsigned 32-bit version. The original chain ID, including any surrounding spaces, enters the hashes.

For bootstrap and before C, a **topology** is a list of named endpoints in that domain. The builder requires at least one peer. It assigns the name `validator-i` to input position i starting at zero. P2P is the validator connection. RPC is the separate application interface.

| Builder | Host | P2P port | RPC port |
| --- | --- | --- | --- |
| `local_topology` | IPv4 loopback | base + 2i | P2P + 1 |
| `remote_topology` | Input host at i | base + 2i | RPC base + i |

All index conversions and arithmetic must fit an unsigned 16-bit integer. The default base of 26,650 gives the first two local peers ports 26,650/26,651 and 26,652/26,653. With base 65,533 the second P2P port fits at 65,535 but its RPC port would be 65,536. Construction fails. Port zero itself passes the arithmetic check.

The builder rejects empty or untrimmed hosts, ASCII whitespace, slash and comma. A colon requires a valid IPv6 address. The P2P address takes the form `/ip4/address/tcp/port`, `/ip6/address/tcp/port` or `/dns4/host/tcp/port`. A repeated literal host/port pair fails even across services. Different host strings can still resolve to the same machine.

**On chain from C (specification).** [COB-11 and COB-21](cobalt-v2.md#appendix-a-formats) carry one P2P multiaddress per validator, 1–256 ASCII bytes. Use exactly one of the three forms above. Use dotted decimal IPv4, [RFC 5952](https://www.rfc-editor.org/rfc/rfc5952) IPv6 without brackets or zone, or a lowercase DNS name. For `/dns4/` require at least two dot-separated labels, at most 253 bytes overall, no final dot and 1–63 letters, digits or interior hyphens per label. Reject numeric names, including dotted IP literals. The last label must contain a letter. Write IPv4 octets and TCP ports in shortest decimal, ports 1–65,535. Reject extra components, whitespace and duplicate address strings. RPC, the local bind address and the separate COB-5 trust connections stay outside this record.

### R2. Match the topology to the round

After assigning endpoints, sort by textual node ID. At eleven peers the sequence begins 0, 1, 10, 2. Peer 10 keeps its original ports.

Throughout this document, `H(tag, bytes)` is lowercase hex of SHA3-384 over the UTF-8 tag, one zero byte and the supplied bytes. The result has 96 characters. The membership ID in the `topology_id` field is H with tag `postfiat.network.membership.v2` over compact Serde JSON `[chain_id, genesis_hash, protocol_version, sorted_node_ids]`. Host, ports and multiaddress are routing data (Appendix [2]). Rebuild old endpoint-bound topology files together before switching the fleet. Thereafter peers can use different routes to the same IDs. Before C reload the configuration to use a new endpoint. No registry key change is needed.

The ID scopes the transcript. Authority comes from the height-specific registered key and the signed frame. In particular a new address does not authorize a replacement ML-DSA key. The ephemeral ML-KEM key belongs to the authenticated hello. See `endpoints_are_routes_not_membership` and `wc1_signed_pull_survives_endpoint_change_and_rejects_tampering`.

**File-based operation.** The node's file reader bounds and deserializes the JSON. It does not repeat construction or recompute the ID. Lookup takes the first matching node ID. The listener checks its own membership and domain against local status. For a round, `active_transport_targets` obtains the roster effective at the block height, including membership changes due then. It requires local participation and an endpoint for every active ID. It excludes self and rejects an empty target list.

With seven active validators, one sender has six targets. One broadcast by each yields 42 directed sends before retries. This cost explains the importance of connection reuse. There is no peer search when a configured address fails.

**Ledger operation (specification).** After committing C and on restart, build targets from [tag 67](chain-state-v1.md#appendix-a-state-rows) and the committee for the height. Refresh on each committed change. Use these rules even on a node with a different bootstrap file.

1. For C + 1 onward compute `topology_id` by the same formula with **all** signing committee IDs, including self, as sorted 64-digit lowercase hex Cobalt IDs. Keep the previous domain through C. At later handovers the outgoing set signs through H + 1, the incoming set from H + 2. Exclude candidate-only IDs, observers, endpoints and keys from the list. A change of address or block key alone leaves this hash unchanged.
2. Maintain a connection to each other signing ID. Dial at its running address when needed. Never substitute a file entry or match by position. A missing or unreachable peer costs one destination. Report it, continue to the others and retry independently under R9. Keep it in the hash and quorum.
3. Let joining members catch up and send Ready before handover. Use the candidate address and key for candidate traffic under the running domain. Keep proposed members’ catch-up access under COB-21. Neither a pending address nor a catch-up session authorizes a block vote. From C + 1 use the R7 v2 handshake with the corresponding ML-DSA-87 block key. Check the expected ID and key for the purpose of each link. Close on mismatch. Apply local outbound restrictions to literal and resolved destinations before dialing. DNS and local reachability never decide whether to accept a block.
4. On commitment of H + 1 install the new targets before sending for H + 2. Stop retries and close validator links for removed or superseded routes and keys. Drop every session bound to an obsolete membership hash. Keep only links whose purpose, domain, ID, route and key still match. Dial missing peers without a restart. Use the same transition at C for C + 1. Discard stale candidate links when a candidate changes. Apply R8 to the refreshed address list.

## 3. Reproduce a frame

A **frame** is metadata that travels with a payload. It contains the message ID, sender, optional recipient, topic, payload hash and payload length in that order. Anyone can compute it. A receiver must establish the sender separately.

### R3. Compute two hashes

Use UTF-8 for labels and text, unsigned decimal integers without leading zeros, and one line feed (LF, byte 10) after **every** displayed line. Substitute the values without braces. Both hashes begin their data with this prefix.

```text
chain_id={chain_id}
genesis_hash={genesis_hash}
protocol_version={protocol_version}
```

For the **payload hash**, append the line `payload_len={length}` with its LF and then the raw payload bytes. Length counts bytes before JSON quoting. Do not add a terminator to the payload. Apply H with tag `postfiat.network.payload.v2`.

For the **message ID**, start again from the common prefix. Append the following lines, using the payload hash as hex text. Apply H with tag `postfiat.network.message.v1`.

```text
from={sender}
to={recipient_or_star}
topic={topic}
payload_hash={payload_hash}
payload_len={length}
```

An absent recipient renders as `*`. A literal recipient named `*` yields the same text. Free-form route fields can also contain line breaks. Consequently the ID alone cannot establish a unique route. The node checks the structured route and authenticates the frame.

Verification checks length and reconstructs the complete frame from the expected domain, supplied routing fields and received payload. Any mismatch fails. The basic functions reject payloads of 134,217,728 bytes or more. They do not enforce all the wire limits below.

### R4. Count the whole message

A **profile** here selects a size ceiling. The caller of `frame_message_for_profile` or `verify_message_payload_for_profile` must supply a positive limit at most 4 MiB (4,194,304 bytes) for Legacy or 128 MiB (134,217,728 bytes) for Root. The convenience functions ending in `_bounded` use Root and assume no extra envelope fields.

These functions additionally bound the chain ID to 256 bytes and sender, topic and any present recipient to 1–255 bytes each. Both hash strings must be 96 lowercase hex characters. The raw payload must be strictly shorter than the limit. Count UTF-8 payloads as JSON strings including quotes and escapes. The library counts non-UTF-8 data as raw bytes. A caller encoding binary data must also budget its actual wire representation.

For the library's JSON wrapper, add 26 bytes for field names and punctuation, the serialized frame, any extra fields including separators, the serialized payload and one final LF. Reject arithmetic overflow. The complete line may equal the limit. `check_complete_wire_frame` requires exactly one LF at the end and none inside. This helper checks length and delimiters only. Callers must enforce the selected profile separately.

### Worked example — why 15 bytes need 358

Take `frames_and_verifies_payloads` from the Rust tests. Use chain `postfiat-local`, genesis `0123456789abcdef` repeated six times, version 1, sender `validator-0`, recipient `validator-1`, topic `batch_reference` and the 15 bytes `{"batch":"abc"}`. The payload hash and message ID, respectively, are

```text
83fbf2e3ae2a6103a4899f6cced370dcec92956186277a323936dedc5181ee7c974718fe77d5c0197262dc703503a033
51acc4433ba6eeb73279e97fc99fba008140d4ae41ae82e9db75a918e5facf051014a2d9cd827d3ec445a7b44c800338
```

The four internal quotes each need an escape. Two outer quotes bring the serialized payload to 21 bytes. With no extra fields the total is **26 + 310 + 21 + 1 = 358**. A 358-byte limit accepts it. A 357-byte limit rejects it. Changing `abc` to `abd` keeps the size but breaks the original hash. A real signed envelope needs additional space for authentication.

## 4. Authenticate the sender

### R5. Identify which traffic is protected

A **signed envelope** is a request with a signature over its frame and network context. A **sealed session** encrypts and authenticates successive records after a signed exchange. The node selects the validator profile only with the `new-devnet-accounts` feature and a readable stored genesis containing a validator profile.

**From C + 1.** Both validators authenticate the R7 v2 session with their expected block keys before exchanging any application data. Carry every request, reply and relay inside it, including votes, proposals, batches, timeouts, pulls, catch-up, Ready, End, attendance and forwarded transactions. Keep required message signatures. A failed dial or wrong identity gets no application traffic. Close on failure. Never send or accept plain traffic or downgrade on retry, including for historical reads. This overrides the earlier transport choices and settings in R5–R9.

Sui’s validator RPC [serves TLS with the network key](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-node/src/lib.rs#L1528-L1539). Its [client can check the expected key](https://github.com/MystenLabs/sui/blob/62b9f371e37e618b7048417e2d232d6cd678c967/crates/sui-tls/src/lib.rs#L64-L79). R7 applies the same identity check in both directions with the committee’s block keys.

**Through C only.** The following table and handler rules describe the earlier transport.

| Outbound operation | Transport selected by the node |
| --- | --- |
| Prepare and Precommit vote requests | Profile nodes share a sealed round session. Legacy nodes sign requests over plain TCP. |
| Certified batch delivery | Profile nodes seal for a member of the next block's roster. For a removed member, signed plain delivery is allowed only for an earlier certified height at which it was a member. Other out-of-roster deliveries fail. Legacy delivery uses a signed envelope. |
| Late attendance vote | Signed one-shot TCP by default. `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session` requires registered profile links and a v2 hello. It uses a separate session with a five-second deadline including setup. Failure does not trigger a plain retry. |
| Transaction copy to each peer | Signed one-shot TCP by default. `POSTFIAT_VALIDATOR_TX_SHARE=session` sends it on a separate v2 session, with one deadline per copy and a budget of five seconds per exchange. The budget bounds the socket steps; the session-pool lock and the handshake computation are not interrupted by it, so an exchange can return later. A receiver takes it only with `POSTFIAT_VALIDATOR_TX_SHARE_ACCEPT=session` (implied by the send setting); otherwise it closes the connection as before. Both settings require registered profile links and a v2 hello. A peer whose last two session exchanges were closed without an answer gets the signed copy for ten minutes; those signatures are made one at a time. See the [safety note](tx-share-over-session-v1.md). |
| Timeout votes and batch pulls | Signed one-shot TCP. The sealed handler refuses them. |
| History reads, health and remote proposals | Signed requests outside the sealed channel. History replies rely on request matching and block verification. |

For vote, batch, attendance and transaction copy requests the receiver checks schema, topology, topic, destination and payload. Outside a session it requires envelope authentication. Inside a session it requires the authenticated peer as sender and rejects an extra envelope signature. Those four request types are the only ones the sealed handler accepts, and the fourth only on a v2 session of a validator that has the accept setting.

### R6. Verify the right key

The signed bytes are the compact Serde JSON encoding of this array, with the structured frame as the last element.

```text
["postfiat-transport-auth-v1", topology_id, chain_id, genesis_hash, protocol_version, frame]
```

Require the authentication schema, signer equal to frame sender, matching registered algorithm and public key, and a valid signature in the indicated context. A signature context is a fixed byte string that distinguishes uses of a key.

| Use | Key | Context |
| --- | --- | --- |
| Legacy envelope | Registry ML-DSA-65 | `postfiat-l1-v2/transport-auth/v1` |
| Profile envelope or v1 hello and reply | Registered SLH-DSA-SHA2-256s link key | `postfiat-l1-v2/validator-link-envelope/v1` |
| v2 hello and reply | Vote key for the current signing epoch, normally ML-DSA-87 or the emergency scheme after retirement | `postfiat-l1-v2/transport-auth/v1` |

A signing epoch is the period for which a roster and key selection apply. Session lookup uses the next block's membership. History reads have a separate admission check so a reader can demonstrate a historical or authorized admission while catching up.

### R7. Establish and use a session

Through C, `POSTFIAT_VALIDATOR_SESSION_HELLO` selects which signature exchange the dialer sends and the listener accepts. Unset or `v1` sends v1 and accepts both. `v2` sends v2 and accepts both. `v2-only` sends and accepts only v2. Other settings fail parsing. **This setting controls hello versions.** It leaves signed plain requests available.

1. The initiator generates a fresh ML-KEM-1024 key pair. This algorithm lets the parties establish a shared secret. The initiator sends a signed hello carrying its public encapsulation key.
2. The listener rejects a hello over 96 KiB, a self-hello or a disallowed version. It verifies R6, imports the key and returns a signed ciphertext. The initiator checks the expected peer, reply version and signature before recovering the secret.
3. Each side derives two AES-256-GCM keys, one per direction. This keeps the first request and first response under different keys even though both counters start at zero.
4. The listener confirms the session when it opens its first protected request with an allowed schema. Application processing can still refuse that request.

**KEM validation and custody.** `crates/crypto_provider/src/mlkem.rs` checks both 12-bit values in each three-byte group of the 1,536-byte polynomial vector against 3329. Exclude the final 32-byte seed. Validate the 3,168-byte expanded local key, its embedded public key and SHA3-256 hash. Check ciphertext length before decapsulation. Never signal implicit rejection as a separate wire error (Appendix [3], §§7.2–7.3).

`transport_session.rs` delegates fresh generation and encapsulation to AWS-LC's system-seeded AES-256 CTR_DRBG (Appendix [4]). No caller-supplied seed enters the live handshake. Provider-owned secret buffers use their drop cleanup. Rust wraps temporary record buffers in `Zeroizing`. Audit provider builds independently for regulated deployment. A passing `wc1_fips203_provider_roundtrip` checks interoperability, not module certification.

**Exchange bytes.** Hello and reply each require exactly `schema`, `from`, `material` and `auth`. The signed frame uses the JSON array `[schema, topology_id, parent, material]` as payload. The hello parent is the empty string. The reply parent is the hello message ID. Material is standard Base64 of the public key or ciphertext, each 1,568 bytes before encoding.

| Version | Hello schema | Reply schema |
| --- | --- | --- |
| v1 | `postfiat-validator-session-mlkem1024-v1` | `postfiat-validator-session-accept-v1` |
| v2 | `postfiat-validator-session-mldsa-v2` | `postfiat-validator-session-accept-v2` |

**Record bytes.** Apply HKDF-SHA384 to the 32-byte shared secret with SHA-384 of the reply message ID **text** as salt. The expansion input is the hello schema followed by `initiator` or `responder` for the sending direction. Use the hello schema as authenticated associated data. The 12-byte nonce consists of four zero bytes and the direction's unsigned 64-bit big-endian counter. Increment with overflow checking. The nonce is implicit.

Append the 16-byte authentication tag to the ciphertext, encode in standard Base64 and end the line with LF. For plaintext limit L, the read cap is `4 × ceil((L + 16) / 3) + 2` bytes. The receiver enforces the decoded limit, authenticates with the next expected counter and requires UTF-8. Repeating record zero when the receiver expects one fails authentication and closes the session.

## 5. Bound work at the listener

### R8. Account for sockets, reads and requests separately

An idle socket occupies a connection. Reading a line needs a frame slot. Processing a complete request needs a request slot until the answer is written. The listener resolves configured hosts once per service pass and groups sources by canonical IP. An address match allocates capacity only.

| Source | Open sockets | Concurrent frame reads | Concurrent requests |
| --- | ---: | ---: | ---: |
| Configured addresses together | 240 | 14 | 14 |
| All other addresses together | 16 | 2 | 2 |
| One other address | 4 | 1 | 1 |

For an address matching m of n topology entries, start with `floor(group limit × m / n)`, clamped between one and the group limit. Cap sockets at 32m and each slot pool at 2m, or 4m when all entries share the address. For one match among seven, the address gets at most min(34, 32) = 32 sockets and two slots in each pool. The pass's `--max-connections` also caps each group's request pool.

An ordinary idle connection waits at most 60 seconds, subject to the configured timeout and a 1 ms floor. Only a confirmed session gets the two-hour idle window. Once data arrives, the frame permit wait and read share a timeout clamped to 1–10,000 ms. The hello's 96 KiB check runs after the listener reads the bounded line. A connection handles at most 4,096 requests including the hello and opened requests later refused.

After bounded frame read, each address group reserves two handler slots for validator timeouts and two separate slots for prepared-batch pulls. A topic selects a queue only. It grants no authentication. Transaction sharing uses separate handler permits, admission queues and per-peer outbound workers. Saturating the share FIFO cannot evict a timeout. Socket and frame budgets are still shared, so this is isolation after framing (Appendix [1]). See `handle_transport_validator_connection` and `wc1_view_growth_and_isolated_timeout_queue`.

Each peer worker delays reconnection after consecutive failures by 100 ms × 2^(failures − 1), capped at 30 seconds, resetting on success. Batch and vote transport failures double their configured base with a 30 second ceiling or the configured base if larger. A transient vote reply resets the reconnect delay. Within a phase, the proposer retries that vote at the configured interval with a 50 ms floor. The phase deadline bounds all vote sleeps. See `reconnect_delay` and `peer_retry_ms`.

## 6. Recover after a lost reply

### R9. Check application state before treating a retry as success

The dialer separates round and relay sessions by purpose, data directory, topology ID, local and peer IDs and address. On reuse it replaces closed, exhausted or hour-old sessions. It rechecks the peer key. A stale cached stream or changed key permits one resend on a fresh session. Record authentication failure ends the exchange.

Suppose the receiver commits block 42 and the reply is lost. The fresh session starts at counter zero. Its record is valid even if the application request repeats. Which evidence matters now depends on the operation.

| Operation | Repeat handling |
| --- | --- |
| Vote | The persisted vote authorization constrains a second request for that phase. A new connection cannot erase a conflicting vote. |
| Certified batch | To return `already_applied`, compare against the stored block at 42, its certification and archived payload. A conflicting block fails even if the local tip is already 43. A differing consensus-v2 certificate for the same block requires independent verification. |
| Missing history | Use signed plain requests up to C and authenticated v2 sessions from C + 1. The server enforces ±120 seconds of clock skew, remembers up to 65,536 nonces and permits one request per second per sender with burst eight. The reader checks the reply ID and verifies the chain and certificates before applying history. |

### R10. Reproduce delivery order offline

`apply_fault_plan` accepts distinct nonblank message IDs. Each drop, duplicate or delay list must contain distinct known IDs. Drop cannot overlap either other list. Duplicate and delay may overlap. Visit input order, omit drops and put each surviving message in the immediate or delayed list. Place a second copy beside its original. Append delayed messages last.

For input A, B, C, D, drop C and both delay and duplicate B. The result is **A, D, B, B**. Delivered count plus drops equals input count plus duplicates (4 + 1 = 4 + 1). Asking to drop B as well rejects the plan. Delay models ordering only. It cannot predict elapsed time or recovery on a real link.

## 7. Rule → code → test

Run `cargo test --locked -p postfiat-network --lib` for the pure examples. Node tests cover different boundaries. Paths in the table are relative to `crates/`. A test in the implementation file is marked “same file”.

| Rules | Implementation | Regression case |
| --- | --- | --- |
| R1–R2 | `network/src/lib.rs` · `topology_from_hosts`, `topology_with_peers` | Same file · `remote_topology_rejects_bad_hosts_and_same_host_port_collisions` |
| R3 | `network/src/lib.rs` · `frame_message`, `verify_message_payload` | Same file · `frames_and_verifies_payloads`, `payload_hash_commits_to_chain_domain` |
| R4 | `network/src/lib.rs` · `check_message_bounds`, `serialized_wire_frame_len` | Same file · `exact_wire_edges`, `legacy_cannot_select_root_limit`, `exact_escaping_and_spoofed_lengths` |
| R5–R6 | `node/src/transport_protocol.rs` · `validate_transport_late_vote_relay`, `validate_session_auth` | `node/src/transport_runtime_tests.rs` · `a_session_relay_that_carries_auth_is_refused`, `a_v2_hello_needs_the_senders_vote_key` |
| R7 | `node/src/transport_session.rs` · `initiate`, `accept`, `Session::open` | Same file · `directional_records_bind_sequence_and_transcript` |
| R8 | `node/src/transport_runtime.rs` · `transport_address_limits`, `handle_transport_validator_connection` | `node/src/transport_runtime_tests.rs` · `transport_limits_address_share_and_frame_time`, `idle_open_connections_leave_request_slots_free` |
| R9 | `node/src/transport_runtime.rs` · `profile_session_exchange`, `node/src/transport_protocol.rs` · `transport_already_applied_ack` | `node/src/transport_runtime_tests.rs` · `a_changed_peer_key_reopens_the_session_and_the_request_succeeds`, `node/src/transport_protocol.rs` · `transport_duplicate_certified_batch_rejects_conflicting_height` |
| R10 | `network/src/lib.rs` · `apply_fault_plan` | Same file · `fault_plan_drops_duplicates_and_delays_messages`, `fault_plan_rejects_unknown_conflicting_and_duplicate_ids` |

The references below mark the limits of these results. Scored gossip [1] is a **SPEC ONLY** comparison. The cited implementation uses configured addresses. The ledger procedure in R1–R2 and mandatory sessions in R5 still need integration tests. TLS 1.3 [2] provides a benchmark for R7. The wire protocol is custom. The session delegates key import and decapsulation to `aws_lc_rs::kem`. The Rust calls alone cannot establish provider validation, secret erasure or certification under [3].

## Appendix: Academic Literature & Standards

1. [GossipSub: Attack-Resilient Message Propagation in the Filecoin and ETH2.0 Networks](https://arxiv.org/pdf/2007.02754) — Dimitris Vyzovitis, Yusef Napora, Dirk McCormick, David Dias, Yiannis Psaras (2020).
2. [The Transport Layer Security (TLS) Protocol Version 1.3](https://www.rfc-editor.org/rfc/rfc8446.html) — Eric Rescorla (2018).
3. [FIPS 203: Module-Lattice-Based Key-Encapsulation Mechanism Standard (ML-KEM)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf) — National Institute of Standards and Technology (NIST) (2024).
4. [NIST SP 800-90A Rev. 1, §10.2.1, CTR_DRBG](https://csrc.nist.gov/pubs/sp/800/90/a/r1/final) — NIST (2015).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Mesh resilience depends on peer selection, scoring, duplicate control and repair. | The implementation uses configured peers, bounded frames and explicit catch-up. | `crates/network/src/lib.rs` · `apply_fault_plan`, `fault_plan_drops_duplicates_and_delays_messages` | Simulation does not implement a scored mesh, decaying penalties, topic isolation or lazy gossip repair. |
| 1. Peer identity survives a route change. | Sign a membership domain and verify registry keys. | `network/src/lib.rs` · `topology_with_peers` | Route distribution remains operational. |
| 2. TLS 1.3 binds authentication to the transcript and separates record keys and counters by direction. | R7 signs the hello and linked reply, derives directional keys and authenticates each record at the expected counter. | `crates/node/src/transport_session.rs` · `initiate`, `accept`, `Session::open` | The custom exchange lacks TLS Finished messages. Record counters cannot detect an application retry on a fresh connection (R9). |
| 3. ML-KEM establishes a shared secret with specified key and ciphertext checks. | The session endpoints use ML-KEM-1024 with expanded-key, modulus, hash and ciphertext size checks, signed frames and directional record keys. | `crates/node/src/transport_session.rs` and `crates/crypto_provider/src/mlkem.rs` · `initiate`, `accept`, `seal`, `open` | FIPS 203 alone does not certify the provider, entropy, HKDF construction, endpoint authentication or coverage of unsealed requests. |
| 4. Generate fresh key material with a seeded DRBG. | Use AWS-LC for key generation and encapsulation. | `transport_session.rs` · `initiate`, `accept` | Entropy quality depends on the deployed platform. |
