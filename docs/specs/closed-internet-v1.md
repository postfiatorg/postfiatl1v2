# The Closed Internet (PFNET/1)

PFNET/1 admits a provisioned peer to one named service. A caller needs a signed
roster entry, the right static key and pair secret, and a credential the service
still accepts. A valid channel gives no signing, spending or voting authority.

The v1 rules below describe the in-process `Gateway` in `crates/network/src/pfnet.rs`.
It consumes complete messages and returns encrypted replies. It opens no sockets.
[Deployment](#operational-deployment-profile) is a separate step.

## Provisioning and revocation

Start with a pinned chain digest, local responder private key, fresh cookie secret,
ML-DSA-65 authority key, revision floor and local `Limits`. `Gateway::new` derives the
responder public key. No grant exists until `install` accepts a complete roster.
No step depends on a newly finalized block.

1. Sign `Roster::signing_bytes()` under context `PFNET/1/roster`. These are the compact
   Serde JSON bytes of `chain`, `responder`, `revision` and `grants` in declaration order.
   Keys and digests are 32-byte arrays. Supply the pair secrets separately in grant order.
2. Match chain and responder, require a strictly newer revision and verify the signature.
   Accept at most 256 grants, strictly ordered by initiator static key, service digest
   and positive epoch. The initiator identifies the peer. Each grant binds one source IP,
   capability digest, validity interval and SHA-256 digest of a nonzero pair secret.
   Reject duplicate secrets, unspecified IPs, an invalid interval or a changed live grant
   under the same tuple. A rejected update installs no partial list.
3. Accept only grants with `starts ≤ now < expires`. Two live epochs for the same peer
   and service must be consecutive. The newer one starts and expires no earlier than the
   older one. Their overlap is at most 300 seconds. A third live epoch fails.
4. A successful replacement drops queued hellos and pending handshakes. Only unchanged
   grants retain sessions and used nonces. Omitting a grant revokes it immediately.
   A signed empty roster revokes all grants. `tick` removes expired grants, sessions
   and orphaned requests. Backward time fails closed.

The gateway uses `Zeroizing` for its private key, cookie secret, installed pair secrets
and queued cleartext. Dropping a channel replaces both live Snow traffic keys.
These operations cover the library's owned state. External copies, crash dumps and
compiler temporaries require separate controls.

## Admission and key confirmation

`Gateway::challenge` and `respond_next` share fixed one-second budgets for all attempts,
per source IP and per service. They check those budgets before cookie issuance or Noise
allocation. Both resolve the presented `Admission` against local policy. A source IP alone
never identifies a peer. Reject an unknown key, wrong chain, responder, service, epoch or
capability digest, a zero or consumed nonce, or an exhausted admission budget.

1. The initiator supplies a fresh 32-byte nonce. Encode context C as ASCII `PFNET/1`,
   one zero byte, ASCII suite name, chain, service, capability digest, big-endian
   64-bit epoch, initiator static, responder static and nonce. Each field after the
   suite except the epoch occupies 32 bytes.
2. `CookieKey::challenge` computes HMAC-SHA256 over ASCII `PFNET/1/cookie`, one zero
   byte, IP version byte, raw IP, big-endian 16-bit source port, big-endian 64-bit
   `floor(now/30)` and C. `respond_next` verifies the current slot and socket before
   building the responder. A cookie only tests the return path. A replay in the same
   slot can still cost a handshake.
3. Snow 0.10.3 pins `Noise_IKpsk2_25519_ChaChaPoly_SHA256` with prologue `C || cookie`.
   The responder static is the IK pre-message. The 96-byte first flight uses
   `e, es, s, ss`. Check the decrypted static against the grant. The 48-byte reply
   uses `e, ee, se, psk`. Both payloads are empty. The [Noise PSK modifier](https://noiseprotocol.org/noise.html#pattern-modifiers)
   mixes the pair secret at the end of the second message. The first flight alone
   cannot demonstrate possession.
4. The initiator encrypts the final handshake hash as a 48-byte confirmation record.
   `Gateway::confirm` consumes the pending entry for that binding and socket. Only
   successful `Pending::confirm` and an unused nonce can open a session. A new exchange
   has fresh ephemerals. Replaying the old confirmation against it fails.

After confirmation the initiator's next sending nonce is 1 and the responder's is 0.
Snow maintains independent directional keys and counters. The low-level `Initiator`
and `CookieKey` APIs implement the handshake alone. Use the gateway for policy enforcement.

## Bounded routing and replay protection

| Capacity in `Limits` | Admission point | When full or expired |
| --- | --- | --- |
| `unverified` | `enqueue` accepts one fixed-size hello | Reject overflow without occupying control capacity |
| `pending` | `respond_next` reserves a separate confirmation slot for 10 seconds | Leave new hellos queued until capacity returns |
| `sessions`, `session_secs` | `confirm` installs the confirmed channel | Refuse excess sessions. Expire at the earlier of grant and session deadlines |
| `requests` | `receive` checks capacity before decrypting | Close the affected session on overflow. Other queues retain their capacity |
| `admissions_per_grant` | Retain each successfully admitted nonce for the live grant | Refuse further admissions instead of evicting replay history |

One ordered Noise transport carries 16 logical streams. They share the direction's
counter. A request encrypts one stream byte (0–15), a 32-byte credential and 1–4,096
body bytes. With the 16-byte tag, that is 50–4,145 bytes on the wire.
`receive` pins the source socket and checks SHA-256 of the credential against the
grant. A malformed, unauthenticated, replayed or out-of-order record on that socket
closes the channel. A wrong socket cannot consume its session.

`dispatch` expires stale state first. It takes the oldest queued request for the
local `Service::id` and calls `Service::authorize` with the peer and credential.
Only acceptance reaches `handle`. The caller cannot select a different route inside
the payload. Replies encrypt the same stream byte and at most 4,096 body bytes.
A failed authorization closes the session. A service error or oversized reply can
occur after handler execution. Applications must protect retries of state-changing work.

The exclusive `nonce_limit` applies to both directions and includes confirmation.
Reconnect with fresh ephemerals and a new client nonce before the limit or deadline.
Never resume traffic keys after losing the counters. Datagram reordering and independent
per-stream flow control are outside v1.

## Regression checks

Run `cargo test -p postfiat-network pfnet` from the repository root.

| Test | Boundary exercised |
| --- | --- |
| `signed_roster_checks_identity_time_audience_and_replacement` | Signature, revision, key binding, source, audience and expiry |
| `rotation_bounds_overlap_and_expires_old_keys` | Rotation interval and expired session removal |
| `quotas_precede_cookie_and_responder_allocation` | All three rate budgets on both paths |
| `cookie_roster_prologue_and_key_confirmation` | Cookie slot, port, PSK, transcript, key confirmation and replay |
| `separate_queues_keep_control_and_dispatch_available` | Saturated input, pending and request capacity |
| `wrong_service_cannot_consume_work_and_revocation_closes_live_sessions` | Service isolation, queued work and pending revocation |
| `authenticated_streams_require_live_credentials_and_reject_replay` | Directional counters, stream bounds, bad credentials and replay |
| `confirmation_race_and_full_nonce_history_fail_closed` | Concurrent reuse of one nonce and exhaustion of the per-grant budget |
| `reconnect_requires_fresh_admission_after_deadline_and_nonce_limit` | Counter exhaustion, time limits and fresh binding |

## Operational deployment profile

No public edge, gateway daemon, key distribution service or production route is
deployed by this library. Before exposing a service, the operator needs to supply
the following controls.

* Provision high-entropy independent pair secrets over an authenticated path.
  Persist the accepted revision outside the process and protect against rollback.
  On restart use fresh cookie material and a newer signed snapshot. Never reissue
  retired secrets. Keep recovery independent of the live chain.
* Supply trusted nondecreasing seconds, enforce clock uncertainty bounds, and call
  `tick` while idle. Stop serving if time is unreliable. Bind the peer address to
  the actual connection. Bound reads before allocation and require at least 32
  request bytes before returning a challenge. Schedule the queues independently.
* Register only intended service handlers. Keep browser traffic and signing sockets
  isolated. Test restart, independent interoperability, memory bounds, contention
  and latency before deployment. The gateway observes endpoints and timing.
* Treat `crates/network/src/lib.rs` framing and `crates/node/src/transport_session.rs`
  validator transport as separate protocols. Their frame ceilings and authentication
  checks grant no PFNET access.

## Appendix: Academic Literature & Standards

The entries retain the catalog metadata. The current byline for entry 2 lists Fiona Johanna Weber. The whitepaper at entry 3 credits Karolin Varner, Benjamin Lipp, Wanja Zaeske, Lisa Schmidt and Prabhpreet Dua.

1. [WireGuard: Next Generation Kernel Network Tunnel](https://www.wireguard.com/papers/wireguard.pdf) — Jason A. Donenfeld (2017).
2. [Post-Quantum WireGuard](https://eprint.iacr.org/2020/379) — Andreas Hulsing, Kai-Chun Ning, Peter Schwabe, Florian Weber, Philip R. Zimmermann (2021).
3. [Rosenpass: Post-Quantum-Secure WireGuard Key Exchange](https://rosenpass.eu/whitepaper.pdf) — Karolin Varner, Benjamin Lipp, Lisa Schmidt, Franziskus Kiefer, Wanja Zaeske (2023).
4. [The Noise Protocol Framework](https://noiseprotocol.org/noise.pdf) — Trevor Perrin (2018).

| Source | PFNET/1 application | Limit |
| --- | --- | --- |
| [1] WireGuard peer routing | `Gateway::resolve` binds the peer key to a service and source. The cookie tests the return path. | Service dispatch only. No IP tunnel or link saturation guarantee. |
| [2] Post-Quantum WireGuard | The roster authority uses ML-DSA-65. The transport uses X25519 and an independently provisioned PSK. | No integrated KEM or inherited post-quantum security proof. |
| [3] Rosenpass | A separate authenticated exchange could supply pair secrets for `install`. | PFNET implements neither that exchange nor automatic distribution. |
| [4] Noise | `handshake`, `Initiator::finish` and `Pending::confirm` bind the transcript and separate transport directions. | The service credential and local policy remain application responsibilities. |
