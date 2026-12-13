# Networking Component Specification v1

**Source baseline** — `postfiatl1v2`, `public/main` at `db159c4e1`. The behavior below depends on build features, stored genesis and runtime settings. Deployment status is outside scope.

**Transport scope** — The node carries profile vote requests over persistent, authenticated ML-KEM-1024 sessions. Some requests still cross TCP in cleartext. See the [traffic matrix](#71-which-traffic-is-sealed) and [open gaps](#10-open-code-gaps).

## 1. Scope and safety rules

| Layer | Responsibility | Source |
| --- | --- | --- |
| `crates/network` | Construct endpoints, hash frames and simulate delivery faults in memory | `crates/network/src/lib.rs:87-181`, `crates/network/src/lib.rs:451-550`, `crates/network/src/lib.rs:552-651` |
| `crates/node` | Select peers, authenticate requests, run TCP sessions, bound work and pull history | `crates/node/src/transport_protocol.rs:1936-1975`, `crates/node/src/transport_runtime.rs:1330-1379`, `crates/node/src/transport_session.rs:319-424` |
| Consensus | Authorize votes and enforce quorum rules independently of delivery | `crates/node/src/consensus_v2_store.rs:232-340`, `crates/ordering_fast/src/lib.rs:336-351` |

The pure library has no sockets, discovery, gossip, keys or replay state. A valid hash alone says nothing about who sent a message. Four rules govern the boundary.

| Rule | Required check | Rust evidence |
| --- | --- | --- |
| 1. Bind domain and payload | Recompute the payload hash, byte length and message ID. Reject any mismatch. | `crates/network/src/lib.rs:488-523` |
| 2. Reject invalid domains | Validate at topology construction, framing and verification. | `crates/network/src/lib.rs:115`, `crates/network/src/lib.rs:461`, `crates/network/src/lib.rs:511`, `crates/network/src/lib.rs:525-550` |
| 3. Allocate distinct ports | Check arithmetic and reject repeated exact `(host, port)` pairs across both services at construction. | `crates/network/src/lib.rs:116-146` |
| 4. Authenticate before acting | For votes, certified batches and attendance, check schema, topology, route, payload and either the pinned session sender or the envelope signature. | `crates/node/src/transport_runtime.rs:487-496`, `crates/node/src/transport_runtime.rs:686-702`, `crates/node/src/transport_runtime.rs:4363-4379`, `crates/node/src/transport_protocol.rs:813-853` |

## 2. Threat model and trust boundary

Assume an adversary can observe, delay, replay or alter traffic, open connections, submit malformed frames and control registered validators.
An authenticated peer can still withhold a vote or send invalid application data. The BFT helpers compute `f = floor((n - 1) / 3)` and quorum `floor(2n / 3) + 1` for nonempty sets (`crates/ordering_fast/src/lib.rs:336-351`). A socket count conveys no voting power.

Trust the local genesis, governance state, registry and topology provisioning. The listener checks local topology membership and matches chain ID, genesis hash and protocol version against local status.
Reading topology JSON alone does less. It bounds the file and deserializes it without rerunning the constructor (G-M2).
See `crates/node/src/transport_protocol.rs:15-55`, `crates/node/src/transport_runtime.rs:1335-1343` and `crates/node/src/transport_protocol.rs:1914-1934`.

### 2.1 Which key authenticates the peer?

`TransportEnvelopeAuth` signs the JSON tuple `(TRANSPORT_AUTH_SCHEMA, topology_id, chain_id, genesis_hash, protocol_version, frame)`.
The frame includes the route, message ID, payload hash and length. The common schema is `postfiat-transport-auth-v1` (`crates/node/src/transport_protocol.rs:996-1009`, `crates/node/src/main_parts/cli_dispatch.rs:338`).

| Path | Identity check | Source |
| --- | --- | --- |
| Legacy signed envelope | Require `signer == frame.from`, ML-DSA-65 and the matching algorithm and public key in `validator_registry.json`. Verify under `TRANSPORT_AUTH_CONTEXT`. | `crates/node/src/lifecycle_queries.rs:9`, `crates/node/src/transport_protocol.rs:717-796`, `crates/node/src/transport_protocol.rs:1011-1018`, `crates/node/src/transport_protocol.rs:1117-1126` |
| Profile signed envelope or v1 handshake | Match the registered SLH-DSA-SHA2-256s link key and verify under `LINK_ENVELOPE_CONTEXT`. History reads have a separate registration rule (§7.4). | `crates/types/src/validator_profile.rs:224-236`, `crates/node/src/transport_protocol.rs:113-147`, `crates/node/src/transport_protocol.rs:503-553` |
| Profile v2 handshake | Match signer, epoch scheme and public key, then verify under `TRANSPORT_AUTH_CONTEXT`. The active vote suite is ML-DSA-87. Retirement selects the emergency SLH key. | `crates/types/src/validator_profile.rs:224-226`, `crates/types/src/validator_profile.rs:258-263`, `crates/types/src/validator_profile/changes.rs:86-98`, `crates/node/src/transport_protocol.rs:473-500` |

The profile lookup checks genesis and resolves the next block's membership from the governance journal, using height 1 when there are no changes.
A v2 signer uses the registered signer socket or the configured vote-key file, defaulting to `validator_keys.json`. Either path must match the epoch key (`crates/node/src/transport_protocol.rs:375-468`, `crates/node/src/validator_signer.rs:132`).
PR #596 (`999cfb821`) makes the signer check reject a missing or mismatched profile link key (`crates/node/src/validator_signer.rs:2059-2083`).
For link signatures the socket path evicts cached file keys. Where file identity is available, an eight-entry cache checks it and the registration before reuse (`crates/node/src/transport_protocol.rs:174-183`, `crates/node/src/transport_protocol.rs:237-240`, `crates/node/src/transport_protocol.rs:289-352`, `crates/node/src/transport_protocol.rs:587-615`).

## 3. Data structures and encodings

The public Rust fields below use Serde's declared names (`crates/network/src/lib.rs:10-64`). Text fields are strings unless marked otherwise.

| Type | Fields in declaration order |
| --- | --- |
| `NetworkDomain` | `chain_id`, `genesis_hash`, `protocol_version: u32` |
| `PeerInfo` | `node_id`, `host`, `p2p_port: u16`, `rpc_port: u16`, `p2p_address` |
| `NetworkTopology` | `topology_id`, the three domain fields, `peers: Vec<PeerInfo>` |
| `FramedMessage` | `message_id`, `from`, `to: Option<String>`, `topic`, `payload_hash`, `payload_len: u64` |
| `FaultPlan` | `drop_message_ids`, `duplicate_message_ids`, `delay_message_ids`, each a vector of strings |
| `FaultDelivery` | `delivered: Vec<FramedMessage>` and string vectors `dropped_message_ids`, `duplicated_message_ids`, `delayed_message_ids` |

Builders return `NetworkError` on failure. Verification returns a boolean. `NetworkTopology::peer` returns the first matching entry or `None` (`crates/network/src/lib.rs:35-39`, `crates/network/src/lib.rs:66-92`, `crates/network/src/lib.rs:488-508`).
For all three network hashes, `hash_hex(tag, bytes)` returns 96 lowercase hex characters encoding `SHA3-384(UTF8(tag) || 0x00 || bytes)` (`crates/crypto_provider/src/lib.rs:246-266`).

## 4. Domain validation and topology construction

### 4.1 Domain rules

`validate_domain` requires a nonblank `chain_id`, exactly 96 lowercase ASCII hex digits in `genesis_hash` and a nonzero `protocol_version`.
Trimming tests emptiness without rewriting the chain ID (`crates/network/src/lib.rs:525-550`).

### 4.2 Ports and multiaddresses

`DEFAULT_BASE_PORT` is 26,650. `local_topology` repeats the IPv4 loopback address and `remote_topology` takes an ordered host slice. Both reject zero peers (`crates/network/src/lib.rs:8`, `crates/network/src/lib.rs:87-118`).

| For zero-based index `i` | Local | Remote |
| --- | --- | --- |
| P2P port | `base_port + 2*i` | `base_port + 2*i` |
| RPC port | `p2p_port + 1` | `rpc_base_port + i` |
| Node ID | `validator-{i}` | `validator-{i}` |

The index conversion, multiplication and additions are checked in `u16`. The builder rejects a collision between any two services on the same literal host (`crates/network/src/lib.rs:120-153`).
Hosts must be nonempty and trimmed, without ASCII whitespace, slash or comma. A colon requires valid IPv6.
The address prefixes are `/ip4/`, `/ip6/` or `/dns4/`, followed by the address and `/tcp/{port}` (`crates/network/src/lib.rs:183-213`).

### 4.3 Ordering, endpoint changes and membership

The builder assigns ports and IDs **before** sorting by textual `node_id`. At 11 peers, `validator-10` precedes `validator-2`.
The ordering changes relative to numeric insertion at that point. The constructor accepts larger lists subject to port checks. Reordering distinct input hosts changes which endpoint receives each label (`crates/network/src/lib.rs:147-159`).

`topology_id` hashes the Serde JSON tuple `(chain_id, genesis_hash, protocol_version, peers)` under `postfiat.network.topology.v1`.
Rebuilding after a host or port edit changes the signed domain even for unchanged peers. Peers using different IDs reject each other's vote requests.
A durable send job can survive a topology change with the same chain and identities. That recovery test does not establish interoperability between different active topology IDs
(`crates/network/src/lib.rs:162-181`, `crates/node/src/transport_protocol.rs:996-1009`, `crates/node/src/transport_protocol.rs:2216-2218`, `crates/node/src/transport_protocol.rs:4742-4834`).

For a round, `active_transport_targets` reads active IDs at the block height, checks local participation and requires a topology entry for every active ID.
It excludes self and rejects an empty target list (`crates/node/src/transport_protocol.rs:1936-1975`).
Profile governance can admit, remove or rotate a member independently of endpoint construction (`crates/types/src/validator_profile/changes.rs:64-103`, `crates/types/src/validator_profile/changes.rs:434-444`).

## 5. Domain-bound message framing

`frame_message` accepts arbitrary payload bytes. The following are hash inputs, separate from TCP line framing.
Each displayed line ends in one LF. Braces denote substitutions. Decimal lengths count payload bytes (`crates/network/src/lib.rs:451-486`, `crates/network/src/lib.rs:510-523`).

```text
chain_id={chain_id}
genesis_hash={genesis_hash}
protocol_version={protocol_version}
```

**Payload hash.** Append `payload_len={length}\n` to the common prefix, append the raw payload without an extra terminator, then hash under `postfiat.network.payload.v2`.

**Message ID.** Append the following lines to the same common prefix and hash under `postfiat.network.message.v1`. An absent recipient renders as `*`.

```text
from={from}
to={recipient_or_star}
topic={topic}
payload_hash={payload_hash}
payload_len={length}
```

**Verification.** Rebuild both hashes from the supplied domain, frame route and payload. Fail on an invalid domain, length mismatch or either hash mismatch (`crates/network/src/lib.rs:488-508`).

**Why length matters.** For two successful checks of one frame the payload lengths are equal. In equal preimages, take that many bytes from the end, then read back the length, decimal version and fixed-width genesis hash.
The remainder fixes the chain ID. Under collision resistance this binds the domain and payload, even if the chain ID contains LF.
This argument does not make the routing text unambiguous. `None` and `Some("*")` render alike, and adjacent free-text fields can absorb delimiters (G-M1).

## 6. Deterministic fault plans

`apply_fault_plan` checks that input IDs are unique and nonblank. Each plan list must contain only known, nonblank IDs without repeats.
Drop conflicts with both duplicate and delay. Duplicate and delay may overlap (`crates/network/src/lib.rs:552-571`, `crates/network/src/lib.rs:611-651`).

The function visits messages in input order. It records drops, appends each survivor to the immediate or delayed queue and places any second copy beside the first.
The delayed queue comes last. Metadata follows input order. A duplicated, delayed message therefore appears twice in the tail (`crates/network/src/lib.rs:573-609`).

```text
delivered.len() + drop_message_ids.len() = messages.len() + duplicate_message_ids.len()
```

Delay here changes order only. This model measures neither elapsed time nor TCP recovery.

## 7. Validator transport, failure and recovery

### 7.1 Which traffic is sealed?

`new-devnet-accounts` compiles `transport_session`. The frame selector also requires a readable stored genesis with a validator profile.
The vote and certified-send paths select sessions when the frame limit differs from the legacy limit (`crates/node/src/transport_cli.rs:4554-4558`, `crates/node/src/transport_protocol.rs:1145-1162`, `crates/node/src/transport_runtime.rs:753-758`, `crates/node/src/transport_runtime.rs:5007-5020`).

| Outbound request | Profile path | Source |
| --- | --- | --- |
| Prepare and Precommit | Sealed round session. The non-profile path signs the request over plain TCP. | `crates/node/src/transport_runtime.rs:5007-5065`, `crates/node/src/transport_runtime.rs:5844-5867` |
| Certified batch | Seal for a next-height member. For an earlier certified height where a now-removed recipient was a member, send a signed plain request. Otherwise reject. Both paths allow 90 s for the apply reply. | `crates/node/src/transport_runtime.rs:753-852` |
| Late attendance | Signed one-shot TCP by default. Optional sealed relay session (§7.4). | `crates/node/src/transport_runtime.rs:3315-3327`, `crates/node/src/transport_runtime.rs:3466-3494` |
| History reads | Signed requests over reusable plain TCP, with request IDs in replies. | `crates/node/src/validator_catch_up.rs:87-97`, `crates/node/src/validator_catch_up.rs:246-296`, `crates/node/src/validator_catch_up.rs:319-376` |
| Remote proposal, health, block-clock fields | Signed requests outside the sealed session. Health also signs the response. | `crates/node/src/transport_runtime.rs:5201-5235`, `crates/node/src/transport_runtime.rs:5371-5429`, `crates/node/src/transport_runtime.rs:3736-3760`, `crates/node/src/transport_runtime.rs:3813-3828` |
| Validator-loop transaction shares and timeout messages | Signed envelope over plain TCP. | `crates/node/src/validator_loop.rs:440-503`, `crates/node/src/validator_loop.rs:548-571` |

**Receiver boundary.** The sealed channel admits only vote, batch and late-vote relay requests.
Each must omit envelope `auth` and name the session peer as sender and the local validator as recipient.
Without a session these handlers require a valid signed envelope. Even `v2-only` restricts hello versions, without imposing encryption on all incoming requests
(`crates/node/src/transport_runtime.rs:2667-2678`, `crates/node/src/transport_runtime.rs:686-702`, `crates/node/src/transport_protocol.rs:820-852`, `crates/node/src/transport_session.rs:140-148`).

### 7.2 Authenticated ML-KEM-1024 sessions

PR #568 (`1d01597dc`) introduced the profile session. PR #630 (`afbebdb09`) added vote-key authentication.
`POSTFIAT_VALIDATOR_SESSION_HELLO` selects a local send and accept policy. Invalid values fail parsing (`crates/node/src/transport_session.rs:8-14`, `crates/node/src/transport_session.rs:109-148`).

| Setting | Sends | Accepts | Key pinned for that handshake version |
| --- | --- | --- | --- |
| `v1` or unset | v1 | v1 and v2 | v1 pins the registered link key |
| `v2` | v2 | v1 and v2 | v2 pins the epoch vote scheme and key |
| `v2-only` | v2 | v2 | Same v2 pin |

The hello and reply are JSON objects with exactly `schema`, `from`, `material` and `auth`. Unknown fields fail.
The signed frame payload is the JSON tuple `(topic, topology_id, parent, material)` with standard Base64 material (`crates/node/src/transport_session.rs:42-90`, `crates/node/src/transport_session.rs:151-201`).

```text
Initiator                                      Responder
fresh ML-KEM-1024 key pair
     signed hello (encapsulation key)  ──────> verify sender, encapsulate
     verify peer, schema and signature <────── signed reply (ciphertext)
decapsulate                                    derive directional keys
     sealed request                    ──────> open, check sender and request
     open reply                        <────── sealed answer or typed refusal
```

1. **Hello.** Generate an ephemeral decapsulation key through `aws_lc_rs::kem` and export its public key. The parent is empty. The v1 topic is `postfiat-validator-session-mlkem1024-v1` and v2 uses `postfiat-validator-session-mldsa-v2` (`crates/node/src/transport_session.rs:8-11`, `crates/node/src/transport_session.rs:379-396`).
2. **Reply.** Reject a self-hello or disallowed version, reconstruct and verify the frame, then import the key and encapsulate. Sign the ciphertext with the hello message ID as parent under `postfiat-validator-session-accept-v1` or `postfiat-validator-session-accept-v2` (`crates/node/src/transport_session.rs:319-368`).
3. **Derivation.** The initiator requires the expected peer and matching reply schema, verifies the signature, then decapsulates. Both sides salt HKDF-SHA384 with SHA-384 of the **reply frame's message ID text**. The hello schema and `initiator` or `responder` label select distinct AES-256-GCM keys (`crates/node/src/transport_session.rs:397-424`, `crates/node/src/transport_session.rs:238-262`, `crates/node/src/transport_session.rs:209-219`).
4. **AEAD records.** Each direction starts at zero. The implicit 12-byte nonce is four zero bytes followed by a big-endian `u64` counter with checked increment. Associated data is the hello schema. Append the 16-byte tag, Base64-encode and delimit by LF. Opening requires the expected counter, valid tag and UTF-8 (`crates/node/src/transport_session.rs:221-227`, `crates/node/src/transport_session.rs:277-317`, `crates/node/src/transport_session.rs:438-456`).

**Reuse and failure.** The pool key comprises data directory, topology ID, local ID, peer ID, address and purpose (`Round` or `Relay`).
The dialer takes the entry out during use and retains up to 128 idle entries. It replaces closed, exhausted or hour-old entries on reuse.
It checks the pinned identity before sending. The receiver rechecks before and after local commit recovery
(`crates/node/src/transport_runtime.rs:5871-5915`, `crates/node/src/transport_runtime.rs:5933-5991`, `crates/node/src/transport_runtime.rs:2454-2457`, `crates/node/src/transport_runtime.rs:2523-2534`, `crates/node/src/main_parts/cli_dispatch.rs:370`).

A stale **cached** stream or changed peer key gets one fresh-session resend. Record authentication failure ends the exchange.
The receiver can continue after a fully written content or busy-store refusal. A broken answer, invalid record or disallowed sealed schema ends the connection.
Application checks must tolerate redelivery across sessions (`crates/node/src/transport_runtime.rs:5684-5719`, `crates/node/src/transport_runtime.rs:5940-5982`, `crates/node/src/transport_runtime.rs:2668-2678`, `crates/node/src/transport_runtime.rs:2722-2727`, `crates/node/src/transport_runtime.rs:2927-2932`, `crates/node/src/transport_runtime.rs:3148-3151`).

### 7.3 Admission and resource limits

PR #492 (`ed1ec35fb`) separates open connections, frame reads and active requests.
The validator service resolves topology hosts once per pass, counts matching peers by canonical IP and splits **inbound** resources into two groups.
IP classification grants capacity only. Authentication still follows §2 (`crates/node/src/transport_runtime.rs:1385-1403`, `crates/node/src/transport_runtime.rs:1504-1544`).

| Source group | Open sockets | Frame slots | Request slots | Caps per IP |
| --- | ---: | ---: | ---: | --- |
| Configured addresses | 240 | 14 | 14 | Proportional share below |
| Other addresses | 16 | 2 | 2 | 4 sockets, 1 frame, 1 request |

For `m` matching peers among `n` topology entries, the share is `floor(group_limit * m / n)` clamped to `[1, group_limit]`.
Cap it again at `32*m` sockets and `2*m` slots per pool (`4*m` slots when all peers share the address).
Each group's request pool is also limited by `--max-connections`, the accepted-connection budget per pass. Refusals do not consume that budget
(`crates/node/src/main_parts/cli_dispatch.rs:347-354`, `crates/node/src/transport_runtime.rs:2084-2108`, `crates/node/src/transport_runtime.rs:1399-1403`, `crates/node/src/transport_runtime.rs:1465-1472`).

| Stage | Enforcement | Source |
| --- | --- | --- |
| Overflow | Best-effort nonblocking `connection` refusal on capacity or worker creation failure. At most 32 lingering refusals, aged out at 1 s on accept polling. | `crates/node/src/transport_runtime.rs:9-20`, `crates/node/src/transport_runtime.rs:1608-1631`, `crates/node/src/transport_runtime.rs:2217-2236`, `crates/node/src/main_parts/cli_dispatch.rs:396-401` |
| First byte | Idle sockets hold no request permit. Ordinary wait is the smaller of 60 s and the configured timeout, with a 1 ms floor. A confirmed session gets 2 h. | `crates/node/src/main_parts/cli_dispatch.rs:359-365`, `crates/node/src/transport_runtime.rs:1834-1860`, `crates/node/src/transport_runtime.rs:2572-2602` |
| Whole frame | After first-byte readiness, acquiring address and group frame permits and reading the line share one timeout clamped to 1–10,000 ms. Require LF and UTF-8. | `crates/node/src/transport_runtime.rs:2116-2120`, `crates/node/src/transport_runtime.rs:2585-2611`, `crates/node/src/transport_protocol.rs:1301-1347` |
| Request | Hold frame permits until the complete request obtains address and group request slots. No FIFO guarantee. A pass ending drains admitted work. Shutdown can interrupt the wait. | `crates/node/src/transport_runtime.rs:2632-2661`, `crates/node/src/transport_runtime.rs:1633-1648` |
| Answer | Release the held store lease before socket output. Writes have a separate timeout capped at 10 s and a 1 s progress window. Pass end bounds stalled reads at 2 s and socket drain at 10 s, with immediate writes still possible. | `crates/node/src/transport_runtime.rs:1929-1954`, `crates/node/src/transport_runtime.rs:1985-2003`, `crates/node/src/transport_runtime.rs:2064-2074`, `crates/node/src/transport_runtime.rs:2143-2194`, `crates/node/src/main_parts/cli_dispatch.rs:388-395` |
| Accounting | 4,096 requests per connection including the hello and opened requests later refused. Retain at most 1,024 summaries and 1 MiB of serialized entries. Bound rejection kind/detail to 128/1,024 bytes. | `crates/node/src/main_parts/cli_dispatch.rs:402-403`, `crates/node/src/transport_runtime.rs:2550-2562`, `crates/node/src/transport_runtime.rs:2690-2699`, `crates/node/src/transport_cli.rs:762-799`, `crates/node/src/transport_protocol.rs:1511-1545` |

**Byte limits.** `MAX_NODE_TRANSPORT_FRAME_BYTES` is 4 MiB. The profile limit is twice 64 MiB, or 128 MiB.
A plain line's LF counts toward the read limit. For sealed plaintext limit `L`, the wire cap is `4 * ceil((L + 16) / 3) + 2` bytes.
The dialer bounds the handshake exchange to 96 KiB. The listener checks hello length in `accept` **after** reading the ordinary bounded line.
Topology and registry file reads have a separate 8 MiB cap
(`crates/node/src/lib.rs:326`, `crates/node/src/transport_cli.rs:37`, `crates/types/src/validator_profile.rs:13-16`, `crates/node/src/transport_session.rs:277-298`, `crates/node/src/transport_session.rs:315-329`, `crates/node/src/transport_runtime.rs:2603-2611`, `crates/node/src/transport_runtime.rs:5910-5914`, `crates/node/src/transport_protocol.rs:15-64`).

**Schema pre-check.** PR #605 (`6c80e2206`) reads one complete JSON value without constructing a `serde_json::Value` tree.
`json_top_level_fields` keeps requested scalars, taking the last repeated key. `StrictDiscard` validates skipped content.
The schema must be a nonblank string of at most 128 bytes (`crates/node/src/transport_protocol.rs:1511`). Vote checks also extract proposal height, view and batch kind and validate embedded JSON.
The typed parse can still allocate before signature verification. Serde private marker keys have a documented edge case
(`crates/node/src/transport_protocol.rs:1554-1608`, `crates/node/src/transport_protocol.rs:1676-1719`, `crates/node/src/transport_protocol.rs:2251-2279`, `crates/node/src/transport_runtime.rs:4363-4379`).

**Persistence.** PR #662 (`fbbf809df`) separates idle time from frame time and configures TCP keepalive after 60 s, at 10 s intervals with three retries on Linux and macOS.
PR #676 (`d301c9214`) grants the long idle window only when the first sealed request opens with an allowed schema. A signed hello alone keeps the ordinary timeout. Confirmation precedes application acceptance
(`crates/node/src/main_parts/cli_dispatch.rs:365-384`, `crates/node/src/transport_runtime.rs:5763-5775`, `crates/node/src/transport_runtime.rs:2553-2557`, `crates/node/src/transport_runtime.rs:2667-2697`).

**Event logs.** PR #674 (`35ac3164b`) makes session setup logging best effort on both ends. A failed listener log write after sending the reply emits a warning and preserves the session.
Opening the configured log at startup and writing ordinary vote events can still propagate errors (`crates/node/src/transport_runtime.rs:1353-1357`, `crates/node/src/transport_runtime.rs:2752-2788`, `crates/node/src/transport_runtime.rs:5916-5932`, `crates/node/src/transport_runtime.rs:2892-2908`).

### 7.4 Replay, liveness and catch-up

Sequence numbers protect records within one direction of one session. They cannot identify the same request freshly sealed after reconnect. Plain frames have deterministic IDs (§5).

| Operation | Additional check | Source |
| --- | --- | --- |
| Health and proposal | Match the health nonce and request ID. Check proposed height and parent height, hash and state root against local state. | `crates/node/src/transport_protocol.rs:926-994`, `crates/node/src/transport_protocol.rs:2338-2359` |
| Vote | Bind proposal height/view, phase and payload. Match the response route, message ID, hash and round. Persist Prepare and Precommit authorizations. | `crates/node/src/transport_protocol.rs:2273-2329`, `crates/node/src/transport_protocol.rs:2496-2521`, `crates/node/src/consensus_v2_store.rs:232-340` |
| Certified delivery | Require a certificate. Check an `already_applied` claim against stored block, certificate and archived payload. Reject conflicts. | `crates/node/src/transport_protocol.rs:2065-2071`, `crates/node/src/transport_protocol.rs:2845-2907`, `crates/node/src/transport_protocol.rs:2943-2961` |
| Transaction sharing | Queue up to 16 share messages per peer (up to 256 entries each), 64 timeout votes and four certificates. Track up to 16,384 received transaction IDs to suppress repeated forwarding. | `crates/node/src/validator_loop.rs:89-93`, `crates/node/src/validator_loop.rs:109`, `crates/node/src/validator_loop.rs:583-638`, `crates/node/src/validator_loop.rs:912-913`, `crates/node/src/validator_loop.rs:1917-1926` |

**Vote deadlines.** Early-quorum phases default to 20 s each. Parallel client workers request votes. Retry pauses respect the remaining phase time, with floors of 1 s for connection refusals and 50 ms for retryable vote refusals.
A recorded conflicting vote is final. All-votes rounds use configured retry budgets and timeouts. The validator loop scales timeouts by view
(`crates/node/src/transport_runtime.rs:6183-6260`, `crates/node/src/transport_runtime.rs:6412-6431`, `crates/node/src/transport_runtime.rs:7628-7646`, `crates/node/src/validator_loop.rs:175-200`).

**Attendance.** After apply, a validator can send its own signed attendance vote concurrently to other topology peers.
PR #677 (`bdbb11942`) adds `POSTFIAT_VALIDATOR_ATTENDANCE_RELAY=session` alongside the `one-shot` default (2 s timeout).
Session mode requires profile links and `v2` or `v2-only`. It reuses or opens a **separate relay session** with a 5 s deadline including setup and one in-flight relay per data directory and target.
A failed session relay has no plaintext fallback
(`crates/node/src/transport_cli.rs:27`, `crates/node/src/transport_runtime.rs:3311-3327`, `crates/node/src/transport_runtime.rs:3355-3395`, `crates/node/src/transport_runtime.rs:3484-3556`, `crates/node/src/transport_runtime.rs:3588-3640`).

The receiver accepts 1–64 votes, all from the sender. It skips occupied `(height, validator)` slots before charging the 600-vote per-sender minute budget and verifying signatures.
The acknowledgement reports received and admitted counts. The sender checks its schema and node ID but does not compare the echoed request ID
(`crates/node/src/transport_runtime.rs:3421-3429`, `crates/node/src/transport_protocol.rs:820-852`, `crates/node/src/block_clock.rs:40-42`, `crates/node/src/block_clock.rs:1014-1089`, `crates/node/src/transport_runtime.rs:3225-3242`).

**Catch-up.** The worker rotates through peers and reuses a plain connection for up to 4,000 requests. It caps read timeouts at 60 s. Failed reads across a pass or a busy local store can trigger up to 30 retries at 2 s intervals.
The server authenticates requests before checking ±120 s skew, a 65,536-entry nonce history and a per-sender bucket of one request/s with burst eight.
One serving slot rests 600 ms between reads (`crates/node/src/validator_catch_up.rs:37-68`, `crates/node/src/validator_catch_up.rs:315-336`, `crates/node/src/validator_catch_up.rs:609-632`, `crates/node/src/validator_catch_up.rs:647-700`, `crates/node/src/validator_catch_up.rs:733-755`, `crates/node/src/validator_catch_up.rs:1148-1169`, `crates/node/src/validator_catch_up.rs:1235-1259`, `crates/node/src/validator_catch_up.rs:1353-1381`).

A profile history reader can prove a genesis or historical admission binding, or present a verifiable council admission. The server still checks the topology route.
The reply echoes the request ID without a transport signature. Catch-up checks the domain and reconstructs each block certificate before applying the batch
(`crates/node/src/transport_protocol.rs:113-139`, `crates/node/src/validator_catch_up.rs:717-747`, `crates/node/src/validator_catch_up.rs:87-97`, `crates/node/src/validator_catch_up.rs:372-378`, `crates/node/src/rpc_cli.rs:5403`, `crates/node/src/rpc_cli.rs:5529-5550`).

PR #613 (`6b2cf0c4f`) also covers local apply failure when local apply precedes certified delivery. The proposer attempts delivery to peers before returning the error so catch-up can recover the block if a peer stores it (`crates/node/src/transport_runtime.rs:8094-8134`).

### 7.5 Vote processing, proposal staging and RPC limits

- **Activation and storage.** PR #547 (`26e68ab6f`) gates compact vote evidence by height (`crates/node/src/transport_runtime.rs:4798-4846`). PR #587 (`8082f8a40`) puts the keyed-ledger publication check after lease acquisition for requests that take a store lease (`crates/node/src/transport_runtime.rs:2429-2472`).
- **Vote policy.** Fresh embedded batches above 3,000,000 bytes including JSON escaping require a verified Precommit or high-QC reproposal exemption. PR #672 (`84a71dad5`) lets profile Precommit reuse a verified Prepare lock, with full validation on a miss. Late Prepare responders can still receive a Precommit request during the phase (`crates/node/src/lib.rs:325`, `crates/node/src/transport_runtime.rs:3869-3880`, `crates/node/src/transport_runtime.rs:4410-4445`, `crates/node/src/transport_runtime.rs:4552-4593`, `crates/node/src/transport_runtime.rs:6545-6560`).
- **Proposal files.** PR #654 (`59e7e8891`) gives each `proposal-requests/` directory a message ID, PID and sequence. Removal on drop is best effort. At 1,024 real directories the sweep skips live owners and removes leftovers at least 600 s old. If still full, admission fails (`crates/node/src/transport_cli.rs:38`, `crates/node/src/transport_runtime.rs:3975-3981`, `crates/node/src/transport_runtime.rs:4015-4053`, `crates/node/src/transport_runtime.rs:4077-4107`).
- **FastPay RPC v2.** PR #654 limits this TLS listener to 128 connections, 16 per IP. A guard holds the slot across the 5 s handshake deadline. The idle read timeout of at least 300 s applies only after success (`crates/node/src/fastpay_rpc_v2.rs:41-48`, `crates/node/src/fastpay_rpc_v2.rs:1640-1697`). Validator sessions use the independent limits in §7.3.

## 8. Tests and proof boundaries

| Evidence | Coverage | Source |
| --- | --- | --- |
| Pure Rust | Nine unit tests for construction, rejection, domain binding and fault plans plus four frame boundary tests (`crates/network/src/lib.rs:915-1044`). Seeded `network-frame` and `network-faults` targets run under the 256-iteration CI command. | `crates/network/src/lib.rs:666-895`, `crates/fuzz_harness/src/main.rs:153-154`, `crates/fuzz_harness/src/main.rs:2173-2231`, `.github/workflows/rust-ci.yml:460-461` |
| Admission and parsing | Idle slots, open cap, frame deadlines, summary budget and schema parity with a documented marker-key exception | `crates/node/src/transport_runtime_tests.rs:906-968`, `crates/node/src/transport_runtime_tests.rs:1148`, `crates/node/src/transport_runtime_tests.rs:1556`, `crates/node/src/transport_runtime_tests.rs:2608-2868` |
| Sessions | Direction, counter, transcript, idle gating, log failures, rotation, removal, corruption, relay isolation and hello versions | `crates/node/src/transport_session.rs:543-565`, `crates/node/src/transport_runtime_tests.rs:3542-3842`, `crates/node/src/transport_runtime_tests.rs:4311-4350`, `crates/node/src/transport_runtime_tests.rs:4443-4569`, `crates/node/src/transport_runtime_tests.rs:5158-5362` |

### Lean model provenance

`formal/lean/network-framing/` is absent from the `db159c4e1` tree. The separate model at `1126b733b` predates the bounded frame helpers. Its historical results do not cover those checks.
Only the citations in this subsection refer to that revision, relative to the model directory.
`lean-check.toml:1-105` lists `network_framing_check` and pins **34 theorem statements** (20 public, 14 private) and **66 definitions**.

| Model | Public / private | Representative theorems |
| --- | ---: | --- |
| `NetworkFraming/Topology.lean:83-313` | 7 / 2 | `buildPeers_local_ports`, `buildPeers_nodup_host_ports`, `buildPeers_ports_in_u16` |
| `NetworkFraming/Framing.lean:91-156` | 6 / 0 | `invalid_domain_rejected_by_verify`, `frame_verify_roundtrip`, `verify_binds_domain_and_payload`, `verify_rejects_cross_domain_or_tampered_payload` |
| `NetworkFraming/FaultPlan.lean:113-468` | 7 / 12 | `applyFaultPlan_delayed_partition`, `applyFaultPlan_exact_multiplicity`, `applyFaultPlan_length_conservation` |

The domain-binding theorems assume `HashModel.EqualLenPayloadHashInjective` for the combined encoding and hash (`NetworkFraming/Framing.lean:47-61`, `NetworkFraming/Framing.lean:133-156`).
The hand-written model abstracts text encoding and omits host parsing, endpoint sorting, authentication and socket behavior. It supplies no mechanical Rust equivalence or transport proof (`README.md:27-71`).

## 9. Academic Conformance & Intentional Design Divergences

### 9.1 NIST FIPS 203 and SP 800-227

[FIPS 203 §§6–8](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf) specifies the KEM. Peer signatures, transcript binding, record encryption and rollout policy are protocol choices (§7.2).
Using ML-KEM-1024 keeps key establishment in category 5 alongside the active ML-DSA-87 vote suite. The larger exchange is amortized across requests.
SHA3-384 binds network content. HKDF uses SHA-384. Neither the digest width nor the suite selection establishes a security rating for the entire protocol.

| Primitive | Byte sizes before encoding | Evidence |
| --- | --- | --- |
| ML-KEM-1024 | Encapsulation key 1,568, expanded decapsulation key 3,168, ciphertext 1,568, shared secret 32. Only the public key and ciphertext travel as handshake material. | [FIPS 203 Table 3](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf#page=48), `crates/node/src/transport_session.rs:345-357`, `crates/node/src/transport_session.rs:381-415` |
| ML-DSA-87 / ML-DSA-65 | Public key, private key, signature respectively 2,592 / 4,896 / 4,627 and 1,952 / 4,032 / 3,309. The legacy suite is category 3. | [FIPS 204](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.204.pdf), `crates/crypto_provider/src/signature/tests.rs:27-49` |
| SLH-DSA-SHA2-256s | Public key 64, private key 128, signature 29,792 | `crates/types/src/validator_profile.rs:225`, `crates/crypto_provider/src/signature/tests.rs:52-56` |

**Address validation.** PR #666 (`ca25d7d93`) added `validate_ml_kem_1024_ek` on PQ address encode and decode.
For a 1,568-byte key it unpacks two 12-bit coefficients per three bytes over the first 1,536 bytes and rejects any coefficient ≥ 3,329. The final 32-byte seed is unrestricted.
Both native and WASM wallet wrappers use that path (`crates/types/src/pq_address.rs:5-23`, `crates/types/src/pq_address.rs:37-65`, `crates/types/src/pq_address.rs:94-174`, `crates/privacy_binius_wallet/src/keys.rs:70-75`, `crates/wallet_wasm/src/lib.rs:1161-1191`).

**Validator boundary.** The handshake calls `aws-lc-rs` 1.18.2 directly. It generates the private key locally and passes the decoded peer key and ciphertext to the provider.
The address helper never runs on this path. No separate Rust decapsulation-key hash check appears here (`crates/node/Cargo.toml:73`, `crates/node/src/transport_session.rs:341-347`, `crates/node/src/transport_session.rs:381-415`).
FIPS 203 §7.3 requires the expected ciphertext and expanded key lengths and a match between the stored hash and SHA3-256 of the embedded encapsulation key. Algorithm 18 separately specifies implicit rejection for a ciphertext that fails re-encryption comparison.
The Rust call sites alone establish neither provider-level validation nor FIPS certification.

Successful authenticated encryption can demonstrate key possession under [SP 800-227 §4.4](https://nvlpubs.nist.gov/nistpubs/SpecialPublications/NIST.SP.800-227.pdf).
The first sealed request supplies that evidence to the listener. A signed hello by itself cannot. Fixed parameters avoid a suite-selection exchange. Dual acceptance permits a staged signature migration, while incompatible KEM or chain-version changes still require coordination (§§4.3, 7.2–7.3).

### 9.2 GossipSub — explicit peering and bounded committees

[Vyzovitis et al., §§4.1.2–6.5](https://arxiv.org/pdf/2007.02754) describe explicit peering outside the mesh as well as a scored mesh with target degree `D=8`.
The explicit-peering analogy fits institutional validators with known counterparties. Direct vote requests take one application hop. With more than eight counterparties a degree-eight mesh can require intermediaries, adding latency to quorum collection.
Keeping the peer list explicit also avoids selecting consensus relays from a population of untrusted identities.

**Committee size matters.** Six nodes appear in a delivery test. The roster digest accepts 1–35 sorted IDs. Neither number defines the active root-profile range.
PR #604 (`ce065d2b1`) caps active validators at **7 before compact recovery and 25 from activation**. Genesis uses height 1 and admissions use their effective height
(`crates/node/src/transport_protocol.rs:5429-5443`, `crates/types/src/validator_profile.rs:311-326`, `crates/types/src/validator_profile.rs:443-449`, `crates/types/src/fastpay_recovery_types.rs:57-82`, `crates/types/src/fastpay_recovery_types.rs:106-126`, `crates/types/src/validator_profile/changes.rs:434-444`).

**Cost and recovery.** Sending to all other members costs `n - 1` sends per origin and `n(n - 1)` if everyone broadcasts once. The attendance loop illustrates this cost (`crates/node/src/transport_runtime.rs:3615-3634`).
Direct retries repeat requests and history pulls recover certified blocks. Neither provides a sliding `mcache` or `IHAVE/IWANT` repair for missed pushes. Governed membership keeps transient WAN loss from changing voting rights. It leaves room for local resource controls against repeated misbehavior (G-M8).
The address limits in §7.3 protect inbound capacity. They supply neither the paper’s P6 collocation penalty nor a reserved `D_out` outbound mesh quota. Separate relay connections reduce contention without providing per-topic bandwidth guarantees (G-M9).

**Observers.** PR #671 (`7b85ac7c5`) routes eligible wallet reads round-robin to configured non-voting `RPC_READ_REPLICAS` and falls back to validators on transport failure, malformed replies or specified declines.
This offloads committed-state reads. It supplies neither block subscriptions nor public peer discovery (`wallet-proxy/rpc-routing.js:1643-1667`, `wallet-proxy/rpc-routing.js:1695-1724`, `wallet-proxy/rpc-routing.js:1773-1785`).

### 9.3 Kademlia — governed membership and configured endpoints

[Maymounkov and Mazières, IPTPS 2002, §§2–4](https://cs.nyu.edu/~anirudh/CSCI-GA.2620-001/papers/kademlia.pdf) use 160-bit IDs, XOR distance, k-buckets and parallel lookup to find contacts under churn.
For an authority-validated L1, proximity to a random ID provides no evidence of voting authority. The node starts from configured endpoints and joins them to the height-specific active set (§4.3).
This is consistent with Cobalt's separate construction of a signature committee from registered keys and its rejection of unknown senders (`crates/consensus_cobalt/src/core_types.rs:490-505`, `crates/consensus_cobalt/src/core_types.rs:545-563`).

Omitting permissionless XOR-DHT bootstrap via `FIND_NODE` and contact replacement removes that route for Sybil or eclipse attacks. It cannot prevent isolation through bad provisioning, DNS failure or a network partition.
A validator can rotate its vote key without changing its ID. An endpoint move still requires compatible topology data.
Parallel vote workers, keepalive and bounded retries address slow contacts without evicting authorities. The validator loop also has 64-job per-peer outbound queues that drop work when full (`crates/node/src/validator_loop.rs:110`, `crates/node/src/validator_loop.rs:1154-1210`). No stale-contact cache discovers alternate endpoints.

## 10. Open Code Gaps

M denotes a safety, availability or verification concern. L denotes a host or port policy issue. These are source-level limitations, without a live severity assessment.

| ID | Remaining limitation at `db159c4e1` | Evidence and verification needed |
| --- | --- | --- |
| G-M1 | The raw framing API permits blank sender/topic. Bounded calls reject empty fields but do not disambiguate LF or the `*` sentinel. | `crates/network/src/lib.rs:461-474`, `crates/network/src/lib.rs:525-543`. Test canonical routing separately from equal-length payload binding. |
| G-M2 | No `NetworkTopology::validate` on load. Duplicate IDs can shadow later entries. Local status checks do not recompute the ID or check all ports. | `crates/network/src/lib.rs:26-39`, `crates/node/src/transport_protocol.rs:51-55`, `crates/node/src/transport_protocol.rs:1914-1934`. Test tampered files. |
| G-M3 / G-M4 | No direct crate test for port overflow or duplicate-plus-delay overlap, and no dedicated topology fuzz target. | `crates/network/src/lib.rs:666-895`, `crates/fuzz_harness/src/main.rs:180-181`. Exercise boundary ports, overlapping plans and host aliases. |
| G-M5 | No pinned-baseline networking Lean package or Rust equivalence check. | §8. Compare concrete Rust preimages and delivery vectors before extending proof claims. |
| G-M6 | Checks vary by handler. Typed parsing can precede authentication. Attendance acknowledgements lack a request-ID check (§7.4). | `crates/node/src/transport_runtime.rs:487-496`, `crates/node/src/transport_runtime.rs:4363-4379`, `crates/node/src/transport_protocol.rs:1581-1598`. Check every handler against both sender paths where applicable. |
| G-M7 | Positional labels and endpoint-bound signatures complicate onboarding, failover and rolling changes. No signed endpoint exchange or chain-version negotiation. | §§4.3, 7.2. Test reorder, rotation and mixed topology IDs independently. |
| G-M8 | No persistent P3a/P3b delivery or P4 invalid-message score, PRUNE cooldown, general per-peer reconnect backoff or pre-verification message-ID cache. Repeated requests can consume verification work. | §§7.3–7.4. Separate retry floors, per-operation deduplication and address quotas from behavioral controls. |
| G-M9 | Inbound quotas do not reserve outbound capacity or enforce IP diversity. The cited controls and tests establish no general per-topic bandwidth guarantee or Byzantine WAN p99 bound. | §§7.3–8. Measure delay, jitter, loss, omissions and duplicate traffic against phase deadlines under load. |
| G-M10 | Cleartext paths expose contents. Sealed paths still expose handshake identities, sizes and timing. No negotiated KEM upgrade. | §§7.1–7.2. Check confidentiality per request type and rollout mode. |
| G-M11 | Provider validation and key lifecycle assurance remain outside the cited Rust evidence. | §9.1. Check [NIST errata](https://csrc.nist.gov/pubs/fips/203/final), key checks, randomness, constant-time implicit rejection and secret disposal before claiming conformance. |
| G-L1 / G-L2 | Raw host comparison admits equivalent spellings. Port zero is allowed. | `crates/network/src/lib.rs:124-153`, `crates/network/src/lib.rs:183-213`. Test canonical IP/DNS forms and define the zero-port policy. |

## Framing and authentication are separate decisions

`crates/network/src/lib.rs` now exposes both the original hash functions and
bounded entry points. A caller choosing `frame_message_for_profile` or
`verify_message_payload_for_profile` supplies a profile and budget. Check the
complete serialized length as well as the payload.

| Layer | Acceptance condition | What remains outside it |
| --- | --- | --- |
| `check_frame_limit_for_profile` | Positive limit no greater than `MAX_LEGACY_NETWORK_FRAME_BYTES` (4 MiB) or `MAX_PROFILE_NETWORK_FRAME_BYTES` (128 MiB) | Selection of the authorized profile |
| `check_message_bounds` | Chain ID at most 256 bytes, sender, topic and present recipient each 1–255 bytes, matching payload length, bounded JSON escaping for text | A sender identity proof or a unique encoding of arbitrary routing strings |
| `check_frame_component_budget`, `check_complete_wire_frame` | Count prefix, envelope, serialized payload and final LF with checked sums. The complete line has exactly one LF at the end and may equal the limit. | Deduplication, bandwidth fairness and per-topic CPU quotas |

`frame_bounds_tests::exact_wire_edges` checks the boundary and malformed delimiters.
**SPEC ONLY / NOT YET IMPLEMENTED** — a general peer discovery service, a scored gossip mesh and authenticated endpoint replacement.

The unbounded primitives and a topology read do not acquire those checks by
construction. Similarly, `accept` in `crates/node/src/transport_session.rs` limits
the hello to 96 KiB, verifies its signature, imports the encapsulation key through
the provider and encapsulates. A successful provider call establishes neither
independent validation of the provider's internal checks nor erasure of every copy
of ephemeral material. `a_changed_peer_key_reopens_the_session_and_the_request_succeeds`
in `crates/node/src/transport_runtime_tests.rs` exercises a key change within a
configured peer relationship. It does not exercise endpoint discovery during a partition.

## Appendix: Academic Literature & Standards

1. [GossipSub: Attack-Resilient Message Propagation in the Filecoin and ETH2.0 Networks](https://arxiv.org/pdf/2007.02754) — Dimitris Vyzovitis, Yusef Napora, Dirk McCormick, David Dias, Yiannis Psaras (2020).
2. [Kademlia: A Peer-to-Peer Information System Based on the XOR Metric](https://pdos.csail.mit.edu/~petar/papers/maymounkov-kademlia-lncs.pdf) — Petar Maymounkov, David Mazieres (2002).
3. [FIPS 203: Module-Lattice-Based Key-Encapsulation Mechanism Standard (ML-KEM)](https://nvlpubs.nist.gov/nistpubs/FIPS/NIST.FIPS.203.pdf) — National Institute of Standards and Technology (NIST) (2024).

| Paper invariant or design objective | Post Fiat design | Code location | Honest gap |
| --- | --- | --- | --- |
| 1. Mesh resilience depends on peer selection, scoring, duplicate control and repair. | The implementation uses configured peers, bounded frames and explicit catch-up. | `crates/network/src/lib.rs` · `apply_fault_plan`, `fault_plan_drops_duplicates_and_delays_messages` | Simulation does not implement a scored mesh, decaying penalties, topic isolation or lazy gossip repair. |
| 2. XOR routing separates node identity from contact addresses and refreshes contacts. | Topology construction incorporates configured hosts and ports. | `crates/network/src/lib.rs` · `topology_from_hosts`, `topology_with_peers`, `remote_topology_rejects_bad_hosts_and_same_host_port_collisions` | Address changes require coordination. No routing buckets, stale-contact replacement or multi-address failover follows. |
| 3. ML-KEM establishes a shared secret with specified key and ciphertext checks. | The session endpoints use ML-KEM-1024, signed frames and directional record keys. | `crates/node/src/transport_session.rs` · `initiate`, `accept`, `seal`, `open` | FIPS 203 alone does not certify the provider, entropy, HKDF construction, endpoint authentication or coverage of unsealed requests. |
